//! Bringing saved sessions over from WinSCP, PuTTY and OpenSSH's config file.

use crate::error::Result;
use crate::store::{self, ProfileInput};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    /// "source:name", used to pick candidates when importing.
    pub key: String,
    /// "winscp" | "putty" | "ssh-config"
    pub source: String,
    pub name: String,
    pub group: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: String,
    pub key_path: String,
    pub has_password: bool,
    /// ssh-config ProxyJump alias, matched to another imported entry by name.
    pub jump: String,
    /// A saved connection already points at this host, port and user.
    pub exists: bool,
}

struct Found {
    candidate: Candidate,
    password: Option<String>,
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if let (Some(h), Some(l)) = (
                bytes.get(i + 1).and_then(|c| (*c as char).to_digit(16)),
                bytes.get(i + 2).and_then(|c| (*c as char).to_digit(16)),
            ) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn candidate(
    source: &str,
    full_name: &str,
    host: &str,
    port: u16,
    user: &str,
    key_path: &str,
    password: Option<String>,
) -> Found {
    // Folders in a session name ("Client/Web") become projects.
    let (group, name) = match full_name.rsplit_once('/') {
        Some((g, n)) => (g.to_string(), n.to_string()),
        None => (String::new(), full_name.to_string()),
    };
    let key_path = key_path.trim().to_string();
    Found {
        candidate: Candidate {
            key: format!("{source}:{full_name}"),
            source: source.into(),
            name,
            group: store::normalize_group(&group),
            host: host.trim().to_string(),
            port: if port == 0 { 22 } else { port },
            username: user.trim().to_string(),
            auth: if key_path.is_empty() {
                "password".into()
            } else {
                "key".into()
            },
            key_path,
            has_password: password.as_deref().is_some_and(|p| !p.is_empty()),
            jump: String::new(),
            exists: false,
        },
        password: password.filter(|p| !p.is_empty()),
    }
}

/// A saved session: its name and its settings.
type Session = (String, HashMap<String, String>);

// ---- WinSCP -------------------------------------------------------------------

/// WinSCP's stored-password obfuscation (used when no master password is set).
fn winscp_password(host: &str, user: &str, encrypted: &str) -> Option<String> {
    const MAGIC: u8 = 0xA3;
    const FLAG: u8 = 0xFF;
    let digits: Vec<u8> = encrypted
        .chars()
        .map(|c| {
            "0123456789ABCDEF"
                .find(c.to_ascii_uppercase())
                .map(|i| i as u8)
        })
        .collect::<Option<_>>()?;
    let mut pos = 0;
    let mut next = || -> u8 {
        if pos + 1 >= digits.len() {
            pos = digits.len();
            return 0;
        }
        let value = !(((digits[pos] << 4).wrapping_add(digits[pos + 1])) ^ MAGIC);
        pos += 2;
        value
    };
    let flag = next();
    let length = if flag == FLAG {
        next();
        next()
    } else {
        flag
    };
    let skip = next() as usize;
    for _ in 0..skip {
        next();
    }
    let bytes: Vec<u8> = (0..length).map(|_| next()).collect();
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if flag == FLAG {
        let key = format!("{user}{host}");
        text = text.strip_prefix(&key)?.to_string();
    }
    Some(text)
}

fn winscp_entry(
    name: &str,
    values: &HashMap<String, String>,
    passwords_usable: bool,
) -> Option<Found> {
    if name == "Default Settings" {
        return None;
    }
    // FSProtocol: 0 SCP, 1/2 SFTP; FTP, WebDAV and S3 aren't SSH.
    if values
        .get("FSProtocol")
        .is_some_and(|p| !matches!(p.as_str(), "0" | "1" | "2"))
    {
        return None;
    }
    let host = values.get("HostName").filter(|h| !h.is_empty())?;
    let user = values.get("UserName").cloned().unwrap_or_default();
    let port = values
        .get("PortNumber")
        .and_then(|p| p.parse().ok())
        .unwrap_or(22);
    let key = values
        .get("PublicKeyFile")
        .map(|k| percent_decode(k))
        .unwrap_or_default();
    let password = if passwords_usable {
        values
            .get("Password")
            .and_then(|p| winscp_password(host, &user, p))
    } else {
        None
    };
    Some(candidate("winscp", name, host, port, &user, &key, password))
}

#[cfg(windows)]
fn read_registry_sessions(path: &str) -> Vec<(String, HashMap<String, String>)> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let Ok(root) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for name in root.enum_keys().flatten() {
        let Ok(key) = root.open_subkey(&name) else {
            continue;
        };
        let mut values = HashMap::new();
        for (value_name, _) in key.enum_values().flatten() {
            let text = key.get_value::<String, _>(&value_name).ok().or_else(|| {
                key.get_value::<u32, _>(&value_name)
                    .ok()
                    .map(|n| n.to_string())
            });
            if let Some(text) = text {
                values.insert(value_name, text);
            }
        }
        out.push((percent_decode(&name), values));
    }
    out
}

#[cfg(not(windows))]
fn read_registry_sessions(_path: &str) -> Vec<(String, HashMap<String, String>)> {
    Vec::new()
}

#[cfg(windows)]
fn winscp_master_password() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Martin Prikryl\WinSCP 2\Configuration\Security")
        .and_then(|k| k.get_value::<u32, _>("UseMasterPassword"))
        .is_ok_and(|v| v != 0)
}

#[cfg(not(windows))]
fn winscp_master_password() -> bool {
    false
}

/// WinSCP can keep its settings in an INI file instead of the registry.
fn read_winscp_ini() -> (Vec<Session>, bool) {
    let Some(path) = dirs::config_dir().map(|d| d.join("WinSCP.ini")) else {
        return (Vec::new(), false);
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return (Vec::new(), false);
    };
    let mut sessions: Vec<Session> = Vec::new();
    let mut master = false;
    let mut section = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_string();
            if let Some(session) = section.strip_prefix("Sessions\\") {
                sessions.push((percent_decode(session), HashMap::new()));
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if section == "Configuration\\Security" && k == "UseMasterPassword" && v != "0" {
            master = true;
        }
        if section.starts_with("Sessions\\") {
            if let Some((_, values)) = sessions.last_mut() {
                values.insert(k.to_string(), percent_decode(v));
            }
        }
    }
    (sessions, master)
}

fn scan_winscp() -> Vec<Found> {
    let mut sessions = read_registry_sessions(r"Software\Martin Prikryl\WinSCP 2\Sessions");
    let mut master = winscp_master_password();
    if sessions.is_empty() {
        let (ini, ini_master) = read_winscp_ini();
        sessions = ini;
        master = ini_master;
    }
    sessions
        .iter()
        .filter_map(|(name, values)| winscp_entry(name, values, !master))
        .collect()
}

// ---- PuTTY --------------------------------------------------------------------

fn scan_putty() -> Vec<Found> {
    read_registry_sessions(r"Software\SimonTatham\PuTTY\Sessions")
        .into_iter()
        .filter(|(name, _)| name != "Default Settings")
        .filter_map(|(name, values)| {
            if values.get("Protocol").is_some_and(|p| p != "ssh") {
                return None;
            }
            let raw = values.get("HostName").filter(|h| !h.is_empty())?;
            let (user_in_host, host) = match raw.split_once('@') {
                Some((u, h)) => (u.to_string(), h.to_string()),
                None => (String::new(), raw.clone()),
            };
            let user = values
                .get("UserName")
                .filter(|u| !u.is_empty())
                .cloned()
                .unwrap_or(user_in_host);
            let port = values
                .get("PortNumber")
                .and_then(|p| p.parse().ok())
                .unwrap_or(22);
            let key = values.get("PublicKeyFile").cloned().unwrap_or_default();
            // PuTTY doesn't store passwords.
            Some(candidate(
                "putty",
                &name.replace('/', " "),
                &host,
                port,
                &user,
                &key,
                None,
            ))
        })
        .collect()
}

// ---- ~/.ssh/config --------------------------------------------------------------

fn scan_ssh_config() -> Vec<Found> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(home.join(".ssh").join("config")) else {
        return Vec::new();
    };

    // Keys ssh would try without an IdentityFile line.
    let default_key = ["id_ed25519", "id_ecdsa", "id_rsa"]
        .iter()
        .map(|k| home.join(".ssh").join(k))
        .find(|p| p.is_file())
        .map(|p: PathBuf| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut found = Vec::new();
    let mut aliases: Vec<String> = Vec::new();
    let mut values: HashMap<String, String> = HashMap::new();
    let mut flush = |aliases: &mut Vec<String>, values: &mut HashMap<String, String>| {
        for alias in aliases.drain(..) {
            if alias.contains(['*', '?', '!']) {
                continue;
            }
            let host = values
                .get("hostname")
                .cloned()
                .unwrap_or_else(|| alias.clone());
            let user = values.get("user").cloned().unwrap_or_default();
            let port = values
                .get("port")
                .and_then(|p| p.parse().ok())
                .unwrap_or(22);
            let key = values
                .get("identityfile")
                .cloned()
                .unwrap_or_else(|| default_key.clone());
            let mut f = candidate("ssh-config", &alias, &host, port, &user, &key, None);
            f.candidate.jump = values.get("proxyjump").cloned().unwrap_or_default();
            found.push(f);
        }
        values.clear();
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = match line.split_once(|c: char| c == '=' || c.is_whitespace()) {
            Some((k, v)) => (
                k.trim().to_ascii_lowercase(),
                v.trim()
                    .trim_start_matches('=')
                    .trim()
                    .trim_matches('"')
                    .to_string(),
            ),
            None => continue,
        };
        match k.as_str() {
            "host" => {
                flush(&mut aliases, &mut values);
                aliases = v.split_whitespace().map(String::from).collect();
            }
            "match" => {
                flush(&mut aliases, &mut values);
            }
            _ => {
                values.entry(k).or_insert(v);
            }
        }
    }
    flush(&mut aliases, &mut values);
    found
}

// ---- public -------------------------------------------------------------------

fn scan_all() -> Result<Vec<Found>> {
    let existing = store::list()?;
    let mut all: Vec<Found> = [scan_winscp(), scan_putty(), scan_ssh_config()]
        .into_iter()
        .flatten()
        .collect();
    for f in &mut all {
        let c = &mut f.candidate;
        c.exists = existing.iter().any(|p| {
            p.host.eq_ignore_ascii_case(&c.host) && p.port == c.port && p.username == c.username
        });
    }
    Ok(all)
}

pub fn scan() -> Result<Vec<Candidate>> {
    Ok(scan_all()?.into_iter().map(|f| f.candidate).collect())
}

/// Save the chosen candidates, optionally inside a project. Returns how many were added.
pub fn apply(keys: &[String], project: &str) -> Result<usize> {
    let project = store::normalize_group(project);
    let chosen: Vec<Found> = scan_all()?
        .into_iter()
        .filter(|f| keys.contains(&f.candidate.key))
        .collect();
    let mut saved: HashMap<String, String> = HashMap::new();
    let mut jumps = Vec::new();
    for f in &chosen {
        let c = &f.candidate;
        let group = match (project.is_empty(), c.group.is_empty()) {
            (true, _) => c.group.clone(),
            (false, true) => project.clone(),
            (false, false) => format!("{project}/{}", c.group),
        };
        let profile = store::save(ProfileInput {
            id: None,
            name: c.name.clone(),
            group,
            host: c.host.clone(),
            port: c.port,
            username: if c.username.is_empty() {
                "root".into()
            } else {
                c.username.clone()
            },
            auth: c.auth.clone(),
            key_path: c.key_path.clone(),
            sudo: false,
            sudo_user: String::new(),
            jump_id: String::new(),
            forwards: Vec::new(),
            watch: false,
            password: f.password.clone(),
            passphrase: None,
        })?;
        saved.insert(c.name.clone(), profile.id.clone());
        if !c.jump.is_empty() {
            jumps.push((profile.id, c.jump.clone()));
        }
    }
    // ProxyJump pointing at another imported alias becomes a jump host.
    let all = store::list()?;
    for (id, alias) in jumps {
        let target = saved
            .get(&alias)
            .cloned()
            .or_else(|| all.iter().find(|p| p.name == alias).map(|p| p.id.clone()));
        if let Some(target) = target.filter(|t| *t != id) {
            store::set_jump(&id, &target)?;
        }
    }
    Ok(chosen.len())
}
