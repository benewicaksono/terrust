//! The optional master password that locks the app, and encrypted backups of
//! connections (including their saved passwords) for moving to another computer.

use crate::error::{Error, Result};
use crate::store::{self, Profile, Snippet};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::pbkdf2;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};

const ITERATIONS: u32 = 600_000;

#[derive(Default)]
pub struct Lock {
    locked: AtomicBool,
}

#[derive(Serialize, Deserialize)]
struct LockFile {
    salt: String,
    hash: String,
    iterations: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockStatus {
    pub enabled: bool,
    pub locked: bool,
}

fn lock_path() -> std::path::PathBuf {
    store::config_dir().join("lock.json")
}

fn read_lock() -> Option<LockFile> {
    serde_json::from_slice(&std::fs::read(lock_path()).ok()?).ok()
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| Error::msg(format!("No randomness available: {e}")))?;
    Ok(bytes)
}

fn derive(password: &str, salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(iterations.max(1)).unwrap(),
        salt,
        password.as_bytes(),
        &mut out,
    );
    out
}

fn verify(file: &LockFile, password: &str) -> bool {
    let (Ok(salt), Ok(hash)) = (B64.decode(&file.salt), B64.decode(&file.hash)) else {
        return false;
    };
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(file.iterations.max(1)).unwrap(),
        &salt,
        password.as_bytes(),
        &hash,
    )
    .is_ok()
}

impl Lock {
    /// Start locked when a master password is set.
    pub fn new() -> Self {
        Lock {
            locked: AtomicBool::new(read_lock().is_some()),
        }
    }

    pub fn status(&self) -> LockStatus {
        LockStatus {
            enabled: read_lock().is_some(),
            locked: self.locked.load(Ordering::SeqCst),
        }
    }

    /// Refuse work that reveals connections or opens sessions while locked.
    pub fn ensure_unlocked(&self) -> Result<()> {
        if self.locked.load(Ordering::SeqCst) {
            Err(Error::msg("Terrust is locked"))
        } else {
            Ok(())
        }
    }

    pub fn unlock(&self, password: &str) -> bool {
        match read_lock() {
            None => {
                self.locked.store(false, Ordering::SeqCst);
                true
            }
            Some(file) if verify(&file, password) => {
                self.locked.store(false, Ordering::SeqCst);
                true
            }
            Some(_) => false,
        }
    }

    pub fn lock_now(&self) {
        if read_lock().is_some() {
            self.locked.store(true, Ordering::SeqCst);
        }
    }

    /// Set, change (current required) or remove (empty `new`) the master password.
    pub fn set(&self, current: &str, new: &str) -> Result<()> {
        if let Some(file) = read_lock() {
            if !verify(&file, current) {
                return Err(Error::msg("The current master password is wrong"));
            }
        }
        if new.is_empty() {
            let _ = std::fs::remove_file(lock_path());
            self.locked.store(false, Ordering::SeqCst);
            return Ok(());
        }
        if new.chars().count() < 6 {
            return Err(Error::msg("Use at least 6 characters"));
        }
        let salt = random::<16>()?;
        let hash = derive(new, &salt, ITERATIONS);
        let file = LockFile {
            salt: B64.encode(salt),
            hash: B64.encode(hash),
            iterations: ITERATIONS,
        };
        std::fs::write(lock_path(), serde_json::to_vec_pretty(&file)?)?;
        Ok(())
    }
}

// ---- encrypted backup -------------------------------------------------------------

#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    version: u32,
    iterations: u32,
    salt: String,
    nonce: String,
    data: String,
}

#[derive(Serialize, Deserialize, Default)]
struct Contents {
    profiles: Vec<Profile>,
    folders: Vec<String>,
    snippets: Vec<Snippet>,
    /// profile id → ("password" | "passphrase") → secret
    secrets: HashMap<String, HashMap<String, String>>,
    known_hosts: serde_json::Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub added: usize,
    pub updated: usize,
    pub snippets: usize,
}

fn cipher(password: &str, salt: &[u8], iterations: u32) -> Result<LessSafeKey> {
    let key = derive(password, salt, iterations);
    Ok(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, &key).map_err(|_| Error::msg("Encryption failed"))?,
    ))
}

pub fn export(path: &str, password: &str) -> Result<usize> {
    if password.chars().count() < 6 {
        return Err(Error::msg("Use a backup password of at least 6 characters"));
    }
    let profiles = store::list()?;
    let mut secrets = HashMap::new();
    for p in &profiles {
        let mut s = HashMap::new();
        for kind in ["password", "passphrase"] {
            if let Some(v) = store::secret(&p.id, kind) {
                s.insert(kind.to_string(), v);
            }
        }
        if !s.is_empty() {
            secrets.insert(p.id.clone(), s);
        }
    }
    let known_hosts = std::fs::read(store::config_dir().join("known_hosts.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(serde_json::Value::Null);
    let contents = Contents {
        profiles,
        folders: store::folders()?,
        snippets: store::snippets()?,
        secrets,
        known_hosts,
    };
    let count = contents.profiles.len();

    let salt = random::<16>()?;
    let nonce = random::<12>()?;
    let mut data = serde_json::to_vec(&contents)?;
    cipher(password, &salt, ITERATIONS)?
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(b"terrust-backup"),
            &mut data,
        )
        .map_err(|_| Error::msg("Encryption failed"))?;
    let envelope = Envelope {
        format: "terrust-backup".into(),
        version: 1,
        iterations: ITERATIONS,
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        data: B64.encode(&data),
    };
    std::fs::write(path, serde_json::to_vec_pretty(&envelope)?)?;
    Ok(count)
}

pub fn import(path: &str, password: &str) -> Result<ImportSummary> {
    let envelope: Envelope = serde_json::from_slice(&std::fs::read(path)?)
        .map_err(|_| Error::msg("This isn’t a Terrust backup file"))?;
    if envelope.format != "terrust-backup" {
        return Err(Error::msg("This isn’t a Terrust backup file"));
    }
    let salt = B64
        .decode(&envelope.salt)
        .map_err(|_| Error::msg("The backup file is damaged"))?;
    let nonce: [u8; 12] = B64
        .decode(&envelope.nonce)
        .ok()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(|| Error::msg("The backup file is damaged"))?;
    let mut data = B64
        .decode(&envelope.data)
        .map_err(|_| Error::msg("The backup file is damaged"))?;
    // The count comes from the file; bound it so a crafted backup can't hang the app.
    if !(1..=10_000_000).contains(&envelope.iterations) {
        return Err(Error::msg("The backup file is damaged"));
    }
    let plain = cipher(password, &salt, envelope.iterations)?
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(b"terrust-backup"),
            &mut data,
        )
        .map_err(|_| Error::msg("Wrong password, or the backup file is damaged"))?;
    let contents: Contents = serde_json::from_slice(plain)?;

    let (added, updated) = store::merge_profiles(contents.profiles)?;
    for (id, secrets) in &contents.secrets {
        for (kind, value) in secrets {
            if kind == "password" || kind == "passphrase" {
                store::set_secret_value(id, kind, value)?;
            }
        }
    }
    store::merge_folders(&contents.folders)?;
    let snippets = store::merge_snippets(contents.snippets)?;
    if let serde_json::Value::Object(hosts) = contents.known_hosts {
        let path = store::config_dir().join("known_hosts.json");
        let mut current: serde_json::Map<String, serde_json::Value> = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        for (k, v) in hosts {
            current.entry(k).or_insert(v);
        }
        std::fs::write(path, serde_json::to_vec_pretty(&current)?)?;
    }
    Ok(ImportSummary {
        added,
        updated,
        snippets,
    })
}
