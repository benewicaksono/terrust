//! SSH keys on this computer: listing the ones in ~/.ssh and making new ones.
//! Installing a key on a server is done through a host session (see
//! `services::Services::exec`), from the interface.

use crate::error::{Error, Result};
use russh::keys::ssh_key::{private::Ed25519Keypair, LineEnding, PrivateKey};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyInfo {
    pub name: String,
    /// Private key file.
    pub path: String,
    /// The public key line, ready for authorized_keys.
    pub public: String,
    pub algorithm: String,
    pub fingerprint: String,
    pub comment: String,
    pub encrypted: bool,
}

fn ssh_dir() -> Result<PathBuf> {
    let dir = dirs::home_dir()
        .ok_or_else(|| Error::msg("No home folder"))?
        .join(".ssh");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Key pairs in ~/.ssh: every `name.pub` whose private half `name` exists.
pub fn list() -> Result<Vec<KeyInfo>> {
    let dir = ssh_dir()?;
    let mut keys = Vec::new();
    for item in std::fs::read_dir(&dir)?.flatten() {
        let path = item.path();
        if path.extension().and_then(|e| e.to_str()) != Some("pub") {
            continue;
        }
        let private = path.with_extension("");
        if !private.is_file() {
            continue;
        }
        let Ok(line) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(public) = russh::keys::ssh_key::PublicKey::from_openssh(line.trim()) else {
            continue;
        };
        let encrypted = std::fs::read_to_string(&private)
            .ok()
            .and_then(|text| PrivateKey::from_openssh(text.trim()).ok())
            .map(|k| k.is_encrypted())
            .unwrap_or(false);
        keys.push(KeyInfo {
            name: private
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path: private.to_string_lossy().into_owned(),
            public: line.trim().to_string(),
            algorithm: public.algorithm().to_string(),
            fingerprint: public.fingerprint(Default::default()).to_string(),
            comment: public.comment().to_string(),
            encrypted,
        });
    }
    keys.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(keys)
}

/// Make a new Ed25519 key pair in ~/.ssh/<name>, optionally protected by a passphrase.
pub fn generate(name: &str, comment: &str, passphrase: &str) -> Result<KeyInfo> {
    let name = name.trim();
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        || name.starts_with('.')
    {
        return Err(Error::msg(
            "Use letters, digits, “-”, “_” or “.” for the key name",
        ));
    }
    let dir = ssh_dir()?;
    let private_path = dir.join(name);
    let public_path = dir.join(format!("{name}.pub"));
    if private_path.exists() || public_path.exists() {
        return Err(Error::msg(format!("~/.ssh/{name} already exists")));
    }

    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| Error::msg(format!("No randomness available: {e}")))?;
    let keypair = Ed25519Keypair::from_seed(&seed);
    let mut key = PrivateKey::from(keypair);
    key.set_comment(comment.trim());
    if !passphrase.is_empty() {
        key = key
            .encrypt(&mut getrandom::SysRng, passphrase)
            .map_err(|e| Error::msg(format!("Could not encrypt the key: {e}")))?;
    }
    let private_text = key
        .to_openssh(LineEnding::LF)
        .map_err(|e| Error::msg(e.to_string()))?;
    let public_text = key
        .public_key()
        .to_openssh()
        .map_err(|e| Error::msg(e.to_string()))?;

    write_private(&private_path, private_text.as_bytes())?;
    std::fs::write(&public_path, format!("{public_text}\n"))?;

    list()?
        .into_iter()
        .find(|k| k.name == name)
        .ok_or_else(|| Error::msg("The key was written but could not be read back"))
}

/// Write a private key readable only by its owner, as OpenSSH requires.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        // Created with 0600 from the start, never briefly readable by others.
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(bytes)?;
    #[cfg(windows)]
    {
        // Remove inherited access and grant only the current user, like
        // `icacls key /inheritance:r /grant:r %USERNAME%:F`.
        use std::os::windows::process::CommandExt;
        if let Ok(user) = std::env::var("USERNAME") {
            let _ = std::process::Command::new("icacls")
                .arg(path)
                .args(["/inheritance:r", "/grant:r"])
                .arg(format!("{user}:F"))
                .creation_flags(0x0800_0000)
                .output();
        }
    }
    Ok(())
}
