//! Saved connection profiles. Everything except secrets lives in a JSON file
//! in the config directory; passwords and key passphrases go to the OS
//! credential store (Windows Credential Manager, macOS Keychain, Secret Service).

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const SERVICE: &str = "terrust";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub group: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// "password" or "key"
    pub auth: String,
    #[serde(default)]
    pub key_path: String,
    /// Run `sudo -su <sudo_user>` after login, and browse files as that user.
    #[serde(default)]
    pub sudo: bool,
    #[serde(default)]
    pub sudo_user: String,
    /// Another saved connection to hop through (a jump host / bastion).
    #[serde(default)]
    pub jump_id: String,
    #[serde(default)]
    pub forwards: Vec<Forward>,
    /// Check this server in the background and notify about problems.
    #[serde(default)]
    pub watch: bool,
    /// Remote folders saved for quick access in the file browser.
    #[serde(default)]
    pub bookmarks: Vec<String>,
    /// Filled in on read; never persisted.
    #[serde(default, skip_deserializing)]
    pub has_password: bool,
    #[serde(default, skip_deserializing)]
    pub has_passphrase: bool,
}

impl Profile {
    pub fn sudo_user(&self) -> &str {
        if self.sudo_user.trim().is_empty() {
            "root"
        } else {
            self.sudo_user.trim()
        }
    }

    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            format!("{}@{}", self.username, self.host)
        } else {
            self.name.clone()
        }
    }
}

/// A local port forward: 127.0.0.1:local_port on this computer reaches
/// remote_host:remote_port as seen from the server.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forward {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
    /// Start whenever a terminal to this server opens.
    #[serde(default)]
    pub auto: bool,
}

/// What the edit form sends. `None` for a secret means "leave it as it is",
/// an empty string means "forget it".
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInput {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub group: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: String,
    #[serde(default)]
    pub key_path: String,
    #[serde(default)]
    pub sudo: bool,
    #[serde(default)]
    pub sudo_user: String,
    #[serde(default)]
    pub jump_id: String,
    #[serde(default)]
    pub forwards: Vec<Forward>,
    #[serde(default)]
    pub watch: bool,
    pub password: Option<String>,
    pub passphrase: Option<String>,
}

pub fn config_dir() -> PathBuf {
    let dir = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("terrust");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn file() -> PathBuf {
    config_dir().join("profiles.json")
}

fn read_raw() -> Result<Vec<Profile>> {
    match std::fs::read(file()) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn write_raw(list: &[Profile]) -> Result<()> {
    // Write-then-rename so a crash can't leave a half-written list.
    let tmp = file().with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(list)?)?;
    std::fs::rename(tmp, file())?;
    Ok(())
}

fn entry(id: &str, kind: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, &format!("{id}:{kind}"))
        .map_err(|e| Error::msg(format!("Credential store unavailable: {e}")))
}

pub fn secret(id: &str, kind: &str) -> Option<String> {
    entry(id, kind).ok()?.get_password().ok()
}

fn set_secret(id: &str, kind: &str, value: &str) -> Result<()> {
    let e = entry(id, kind)?;
    if value.is_empty() {
        let _ = e.delete_credential();
        Ok(())
    } else {
        e.set_password(value)
            .map_err(|e| Error::msg(format!("Could not save to the credential store: {e}")))
    }
}

// ---- projects ---------------------------------------------------------------
// A connection's `group` is a project path such as "Client A/Staging". The
// folder list is kept separately so that a project can exist while empty.

pub fn normalize_group(group: &str) -> String {
    group
        .split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn folders_file() -> PathBuf {
    config_dir().join("folders.json")
}

pub fn folders() -> Result<Vec<String>> {
    match std::fs::read(folders_file()) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn write_folders(list: &mut Vec<String>) -> Result<()> {
    list.sort();
    list.dedup();
    std::fs::write(folders_file(), serde_json::to_vec_pretty(list)?)?;
    Ok(())
}

fn is_inside(path: &str, folder: &str) -> bool {
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub fn folder_create(path: &str) -> Result<String> {
    let path = normalize_group(path);
    if path.is_empty() {
        return Err(Error::msg("The project needs a name"));
    }
    let mut list = folders()?;
    list.push(path.clone());
    write_folders(&mut list)?;
    Ok(path)
}

/// Rename a project or move it under another one. Sub-projects and the
/// connections inside follow.
pub fn folder_rename(from: &str, to: &str) -> Result<()> {
    let from = normalize_group(from);
    let to = normalize_group(to);
    if from.is_empty() || to.is_empty() {
        return Err(Error::msg("The project needs a name"));
    }
    if from == to {
        return Ok(());
    }
    if is_inside(&to, &from) {
        return Err(Error::msg("A project can't be moved into itself"));
    }
    let remap = |path: &str| -> String {
        if is_inside(path, &from) {
            format!("{to}{}", &path[from.len()..])
        } else {
            path.to_string()
        }
    };
    let mut profiles = read_raw()?;
    for p in &mut profiles {
        p.group = remap(&p.group);
    }
    write_raw(&profiles)?;
    let mut list: Vec<String> = folders()?.iter().map(|f| remap(f)).collect();
    list.push(to);
    write_folders(&mut list)
}

/// Remove a project and its sub-projects. Connections inside are kept and
/// move up to the parent project.
pub fn folder_delete(path: &str) -> Result<()> {
    let path = normalize_group(path);
    if path.is_empty() {
        return Ok(());
    }
    let parent = path
        .rsplit_once('/')
        .map(|(p, _)| p.to_string())
        .unwrap_or_default();
    let mut profiles = read_raw()?;
    for p in &mut profiles {
        if is_inside(&p.group, &path) {
            p.group = parent.clone();
        }
    }
    write_raw(&profiles)?;
    let mut list = folders()?;
    list.retain(|f| !is_inside(f, &path));
    if !parent.is_empty() {
        list.push(parent);
    }
    write_folders(&mut list)
}

pub fn set_bookmarks(id: &str, bookmarks: Vec<String>) -> Result<()> {
    let mut profiles = read_raw()?;
    let p = profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::msg("This connection no longer exists"))?;
    p.bookmarks = bookmarks;
    write_raw(&profiles)
}

pub fn set_watch(id: &str, watch: bool) -> Result<()> {
    let mut profiles = read_raw()?;
    let p = profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::msg("This connection no longer exists"))?;
    p.watch = watch;
    write_raw(&profiles)
}

pub fn set_secret_value(id: &str, kind: &str, value: &str) -> Result<()> {
    set_secret(id, kind, value)
}

/// Add connections from a backup; ones with the same id are replaced.
pub fn merge_profiles(incoming: Vec<Profile>) -> Result<(usize, usize)> {
    let mut list = read_raw()?;
    let (mut added, mut updated) = (0, 0);
    for mut p in incoming {
        p.has_password = false;
        p.has_passphrase = false;
        match list.iter_mut().find(|x| x.id == p.id) {
            Some(existing) => {
                *existing = p;
                updated += 1;
            }
            None => {
                list.push(p);
                added += 1;
            }
        }
    }
    write_raw(&list)?;
    Ok((added, updated))
}

pub fn merge_folders(incoming: &[String]) -> Result<()> {
    let mut list = folders()?;
    list.extend(
        incoming
            .iter()
            .map(|f| normalize_group(f))
            .filter(|f| !f.is_empty()),
    );
    write_folders(&mut list)
}

pub fn merge_snippets(incoming: Vec<Snippet>) -> Result<usize> {
    let mut list = snippets()?;
    let mut count = 0;
    for s in incoming {
        if !list.iter().any(|x| x.id == s.id) {
            list.push(s);
            count += 1;
        }
    }
    write_snippets(&list)?;
    Ok(count)
}

pub fn set_jump(id: &str, jump_id: &str) -> Result<()> {
    let mut profiles = read_raw()?;
    if let Some(p) = profiles.iter_mut().find(|p| p.id == id) {
        p.jump_id = jump_id.to_string();
    }
    write_raw(&profiles)
}

pub fn profile_move(id: &str, group: &str) -> Result<()> {
    let group = normalize_group(group);
    let mut profiles = read_raw()?;
    let profile = profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::msg("This connection no longer exists"))?;
    profile.group = group.clone();
    write_raw(&profiles)?;
    remember_folder(&group)
}

/// Once a project has held a connection it stays, even if it is emptied later.
fn remember_folder(group: &str) -> Result<()> {
    if group.is_empty() {
        return Ok(());
    }
    let mut list = folders()?;
    if list.iter().any(|f| f == group) {
        return Ok(());
    }
    list.push(group.to_string());
    write_folders(&mut list)
}

pub fn list() -> Result<Vec<Profile>> {
    let mut list = read_raw()?;
    for p in &mut list {
        p.has_password = secret(&p.id, "password").is_some();
        p.has_passphrase = secret(&p.id, "passphrase").is_some();
    }
    Ok(list)
}

pub fn get(id: &str) -> Result<Profile> {
    read_raw()?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::msg("This connection no longer exists"))
}

pub fn valid_unix_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '$'))
        && !s.starts_with('-')
}

pub fn save(input: ProfileInput) -> Result<Profile> {
    if input.host.trim().is_empty() {
        return Err(Error::msg("Host is required"));
    }
    if input.username.trim().is_empty() {
        return Err(Error::msg("Username is required"));
    }
    let sudo_user = input.sudo_user.trim().to_string();
    if input.sudo && !sudo_user.is_empty() && !valid_unix_name(&sudo_user) {
        return Err(Error::msg("The sudo user name contains invalid characters"));
    }

    let mut list = read_raw()?;
    let id = input
        .id
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    if input.jump_id == id {
        return Err(Error::msg("A connection can't jump through itself"));
    }
    let mut forwards = input.forwards.clone();
    for f in &mut forwards {
        if f.id.is_empty() {
            f.id = uuid::Uuid::new_v4().to_string();
        }
        f.remote_host = f.remote_host.trim().to_string();
        if f.remote_host.is_empty() {
            f.remote_host = "127.0.0.1".into();
        }
        if f.local_port == 0 || f.remote_port == 0 {
            return Err(Error::msg(
                "Each port forward needs a local and a remote port",
            ));
        }
    }
    let profile = Profile {
        id: id.clone(),
        name: input.name.trim().to_string(),
        group: normalize_group(&input.group),
        host: input.host.trim().to_string(),
        port: if input.port == 0 { 22 } else { input.port },
        username: input.username.trim().to_string(),
        auth: if input.auth == "key" {
            "key".into()
        } else {
            "password".into()
        },
        key_path: input.key_path.trim().to_string(),
        sudo: input.sudo,
        sudo_user,
        jump_id: input.jump_id.trim().to_string(),
        forwards,
        watch: input.watch,
        // Bookmarks aren't part of the form; keep what the connection had.
        bookmarks: list
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.bookmarks.clone())
            .unwrap_or_default(),
        has_password: false,
        has_passphrase: false,
    };

    if let Some(pw) = &input.password {
        set_secret(&id, "password", pw)?;
    }
    if let Some(pp) = &input.passphrase {
        set_secret(&id, "passphrase", pp)?;
    }

    match list.iter_mut().find(|p| p.id == id) {
        Some(existing) => *existing = profile.clone(),
        None => list.push(profile.clone()),
    }
    write_raw(&list)?;
    remember_folder(&profile.group)?;
    Ok(profile)
}

pub fn delete(id: &str) -> Result<()> {
    let mut list = read_raw()?;
    list.retain(|p| p.id != id);
    write_raw(&list)?;
    for kind in ["password", "passphrase"] {
        if let Ok(e) = entry(id, kind) {
            let _ = e.delete_credential();
        }
    }
    Ok(())
}

pub fn duplicate(id: &str) -> Result<Profile> {
    let src = get(id)?;
    let input = ProfileInput {
        id: None,
        name: format!("{} copy", src.label()),
        group: src.group.clone(),
        host: src.host.clone(),
        port: src.port,
        username: src.username.clone(),
        auth: src.auth.clone(),
        key_path: src.key_path.clone(),
        sudo: src.sudo,
        sudo_user: src.sudo_user.clone(),
        jump_id: src.jump_id.clone(),
        forwards: src
            .forwards
            .iter()
            .map(|f| Forward {
                id: String::new(),
                ..f.clone()
            })
            .collect(),
        watch: src.watch,
        password: secret(id, "password"),
        passphrase: secret(id, "passphrase"),
    };
    save(input)
}

// ---- snippets -----------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub command: String,
    /// Press Enter after typing the command.
    #[serde(default)]
    pub run: bool,
}

fn snippets_file() -> PathBuf {
    config_dir().join("snippets.json")
}

pub fn snippets() -> Result<Vec<Snippet>> {
    match std::fs::read(snippets_file()) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn write_snippets(list: &[Snippet]) -> Result<()> {
    std::fs::write(snippets_file(), serde_json::to_vec_pretty(list)?)?;
    Ok(())
}

pub fn snippet_save(mut snippet: Snippet) -> Result<Snippet> {
    if snippet.name.trim().is_empty() || snippet.command.is_empty() {
        return Err(Error::msg("A snippet needs a name and a command"));
    }
    snippet.name = snippet.name.trim().to_string();
    if snippet.id.is_empty() {
        snippet.id = uuid::Uuid::new_v4().to_string();
    }
    let mut list = snippets()?;
    match list.iter_mut().find(|s| s.id == snippet.id) {
        Some(existing) => *existing = snippet.clone(),
        None => list.push(snippet.clone()),
    }
    write_snippets(&list)?;
    Ok(snippet)
}

pub fn snippet_delete(id: &str) -> Result<()> {
    let mut list = snippets()?;
    list.retain(|s| s.id != id);
    write_snippets(&list)
}
