//! The file browser: remote directories over SFTP, local ones through std.

use crate::error::{Error, Result};
use crate::ssh::{self, Connected};
use crate::store::Profile;
use base64::Engine;
use parking_lot::Mutex;
use russh::ChannelMsg;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::FileAttributes;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use tauri::AppHandle;
use tokio::io::AsyncReadExt;
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;

/// Marks errors caused by a dropped connection so the UI can reconnect.
pub const SESSION_CLOSED: &str = "SESSION_CLOSED";

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    /// Seconds since the epoch; 0 when unknown.
    pub modified: u64,
    /// e.g. "rwxr-xr-x"; empty on platforms without POSIX modes.
    pub perms: String,
    /// Permission bits including setuid/setgid/sticky (0o7777); 0 when unknown.
    pub mode: u32,
    pub owner: String,
    pub group: String,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
}

type NameMaps = (HashMap<u32, String>, HashMap<u32, String>);

pub struct Remote {
    pub sftp: SftpSession,
    // Dropping the connection closes it, so it lives with the session.
    pub conn: Connected,
    names: OnceCell<NameMaps>,
    /// Who commands should run as: the user the SFTP server runs as through
    /// sudo, or None for the login user.
    run_as: Option<String>,
    login: String,
    sudo_pw: tokio::sync::Mutex<Option<Option<String>>>,
}

impl Remote {
    pub fn new(sftp: SftpSession, conn: Connected) -> Self {
        Remote {
            sftp,
            conn,
            names: OnceCell::new(),
            run_as: None,
            login: String::new(),
            sudo_pw: Default::default(),
        }
    }

    /// How to become `run_as`: None when sudo needs no password.
    async fn sudo_mode(&self, app: &AppHandle, user: &str) -> Result<Option<String>> {
        let mut cached = self.sudo_pw.lock().await;
        if cached.is_none() {
            *cached = Some(
                ssh::sudo_password(app, &self.conn, &self.login, user, "work with these files")
                    .await?,
            );
        }
        Ok(cached.as_ref().unwrap().clone())
    }

    /// Run a program (no shell) in `cwd`, as the same user the file browser
    /// works as, so it can touch what the browser shows.
    pub async fn run(&self, app: &AppHandle, cwd: &str, argv: &[String]) -> Result<(u32, String)> {
        let quoted: Vec<String> = argv.iter().map(|a| shell_quote(a)).collect();
        let inner = format!("cd {} && {}", shell_quote(cwd), quoted.join(" "));
        let wrapped = format!("sh -c {} 2>&1", shell_quote(&inner));
        let handle = &self.conn.handle;
        let Some(user) = &self.run_as else {
            return ssh::exec_for(handle, &wrapped, None, LONG_RUN).await;
        };
        match self.sudo_mode(app, user).await? {
            None => {
                let command = format!("sudo -n -u {user} {wrapped}");
                ssh::exec_for(handle, &command, None, LONG_RUN).await
            }
            Some(pw) => {
                let rest = format!("-u {user} {wrapped}");
                ssh::exec_sudo(handle, &rest, &pw, b"", LONG_RUN).await
            }
        }
    }

    /// Start a shell script as that same user and return its channel, any
    /// output already received, and the exit code if it is already over.
    async fn start(
        &self,
        app: &AppHandle,
        script: &str,
    ) -> Result<(russh::Channel<russh::client::Msg>, Vec<u8>, Option<u32>)> {
        let wrapped = format!("sh -c {} 2>&1", shell_quote(script));
        let handle = &self.conn.handle;
        let command = match &self.run_as {
            None => wrapped,
            Some(user) => match self.sudo_mode(app, user).await? {
                None => format!("sudo -n -u {user} {wrapped}"),
                Some(pw) => {
                    return ssh::sudo_channel(handle, &format!("-u {user} {wrapped}"), &pw).await
                }
            },
        };
        let channel = handle.channel_open_session().await?;
        channel.exec(true, command).await?;
        Ok((channel, Vec::new(), None))
    }

    /// uid → user and gid → group, read once from the server's own files.
    async fn names(&self) -> &NameMaps {
        self.names
            .get_or_init(|| async {
                let parse = |text: Vec<u8>| -> HashMap<u32, String> {
                    String::from_utf8_lossy(&text)
                        .lines()
                        .filter_map(|line| {
                            let mut parts = line.split(':');
                            let name = parts.next()?;
                            let id = parts.nth(1)?.parse().ok()?;
                            Some((id, name.to_string()))
                        })
                        .collect()
                };
                let users = self
                    .sftp
                    .read("/etc/passwd")
                    .await
                    .map(parse)
                    .unwrap_or_default();
                let groups = self
                    .sftp
                    .read("/etc/group")
                    .await
                    .map(parse)
                    .unwrap_or_default();
                (users, groups)
            })
            .await
    }
}

#[derive(Default)]
pub struct Browsers {
    sessions: Mutex<HashMap<String, Arc<Remote>>>,
    /// Copies in progress, by the ticket the interface gave them.
    copies: Mutex<HashMap<String, CancellationToken>>,
}

/// A copy in progress; dropping it takes it off the list.
pub struct RunningCopy<'a> {
    browsers: &'a Browsers,
    ticket: String,
    pub stop: CancellationToken,
}

impl Drop for RunningCopy<'_> {
    fn drop(&mut self) {
        self.browsers.copies.lock().remove(&self.ticket);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub id: String,
    pub home: String,
}

/// Whether a name that came from a server can be used as a file name here.
/// On Windows `\\` and `:` would let a server-chosen name escape the folder it
/// is saved in, so those (and other reserved characters) are refused.
pub fn safe_local_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return false;
    }
    if cfg!(windows) {
        !name
            .chars()
            .any(|c| matches!(c, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*') || (c as u32) < 32)
    } else {
        true
    }
}

const LONG_RUN: std::time::Duration = std::time::Duration::from_secs(600);

/// Quote a value for a POSIX shell.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn join_remote(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn mode_string(mode: u32) -> String {
    let mut s = String::with_capacity(9);
    for shift in [6u32, 3, 0] {
        let bits = (mode >> shift) & 7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    s
}

impl Browsers {
    pub fn get(&self, id: &str) -> Result<Arc<Remote>> {
        let mut sessions = self.sessions.lock();
        let remote = sessions
            .get(id)
            .cloned()
            .ok_or_else(|| Error::msg(format!("{SESSION_CLOSED}: The file session is closed")))?;
        if remote.conn.is_closed() {
            sessions.remove(id);
            return Err(Error::msg(format!(
                "{SESSION_CLOSED}: The connection to the server was lost"
            )));
        }
        Ok(remote)
    }

    pub async fn open(&self, app: &AppHandle, profile: &Profile) -> Result<Opened> {
        let conn = ssh::connect(app, profile, &|_| {}).await?;
        let sftp = ssh::open_sftp(app, &conn, profile).await?;
        sftp.set_timeout(30);
        let home = sftp.canonicalize(".").await?;
        let id = uuid::Uuid::new_v4().to_string();
        let mut remote = Remote::new(sftp, conn);
        remote.login = profile.username.clone();
        if profile.sudo && profile.username != profile.sudo_user() {
            remote.run_as = Some(profile.sudo_user().to_string());
        }
        self.sessions.lock().insert(id.clone(), Arc::new(remote));
        Ok(Opened { id, home })
    }

    pub fn close(&self, id: &str) {
        self.sessions.lock().remove(id);
    }

    pub fn start_copy(&self, ticket: &str) -> RunningCopy<'_> {
        let stop = CancellationToken::new();
        self.copies.lock().insert(ticket.to_string(), stop.clone());
        RunningCopy {
            browsers: self,
            ticket: ticket.to_string(),
            stop,
        }
    }

    pub fn stop_copy(&self, ticket: &str) {
        if let Some(stop) = self.copies.lock().get(ticket) {
            stop.cancel();
        }
    }

    pub fn copying(&self) -> bool {
        !self.copies.lock().is_empty()
    }
}

/// Run an SFTP operation, turning a failure caused by a dropped connection
/// into the SESSION_CLOSED marker.
pub async fn guarded<T>(
    remote: &Remote,
    work: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    match work.await {
        Err(_) if remote.conn.is_closed() => Err(Error::msg(format!(
            "{SESSION_CLOSED}: The connection to the server was lost"
        ))),
        other => other,
    }
}

pub async fn list_remote(remote: &Remote, path: &str) -> Result<Vec<Entry>> {
    let (users, groups) = remote.names().await;
    let mut entries = Vec::new();
    for item in remote.sftp.read_dir(path).await? {
        let name = item.file_name();
        let full = join_remote(path, &name);
        let meta = item.metadata();
        let is_symlink = meta.is_symlink();
        let mut is_dir = meta.is_dir();
        let mut size = meta.size.unwrap_or(0);
        if is_symlink {
            // Follow the link so a linked directory can be opened like one.
            if let Ok(target) = remote.sftp.metadata(full.as_str()).await {
                is_dir = target.is_dir();
                size = target.size.unwrap_or(size);
            }
        }
        let name_of = |map: &HashMap<u32, String>, id: Option<u32>| {
            id.map(|id| map.get(&id).cloned().unwrap_or_else(|| id.to_string()))
                .unwrap_or_default()
        };
        entries.push(Entry {
            name,
            path: full,
            is_dir,
            is_symlink,
            size: if is_dir { 0 } else { size },
            modified: meta.mtime.unwrap_or(0) as u64,
            perms: meta.permissions.map(mode_string).unwrap_or_default(),
            mode: meta.permissions.map(|m| m & 0o7777).unwrap_or(0),
            owner: name_of(users, meta.uid),
            group: name_of(groups, meta.gid),
            uid: meta.uid,
            gid: meta.gid,
        });
    }
    Ok(entries)
}

/// Delete a remote file or a whole directory tree. Symlinks are removed, never followed.
pub async fn remove_remote(sftp: &SftpSession, path: &str) -> Result<()> {
    let meta = sftp.symlink_metadata(path).await?;
    if !meta.is_dir() {
        return Ok(sftp.remove_file(path).await?);
    }
    let mut stack = vec![(path.to_string(), false)];
    while let Some((dir, visited)) = stack.pop() {
        if visited {
            sftp.remove_dir(dir.as_str()).await?;
            continue;
        }
        stack.push((dir.clone(), true));
        for item in sftp.read_dir(dir.as_str()).await? {
            let child = join_remote(&dir, &item.file_name());
            if item.metadata().is_dir() {
                stack.push((child, false));
            } else {
                sftp.remove_file(child.as_str()).await?;
            }
        }
    }
    Ok(())
}

// ---- copying in place -----------------------------------------------------------

/// Something to copy: where it is, and the full path its copy gets.
#[derive(Deserialize, Clone)]
pub struct CopyItem {
    pub from: String,
    pub to: String,
}

/// Copies pairs of paths ($1 → $2, $3 → $4, …). Prints its process id, then a
/// line per finished pair; anything else it prints is an error message from cp.
/// An existing target of the same name is merged into, as cp does. Stopping it
/// (TERM) removes a half-made copy, but only one that this script created.
const COPY_SCRIPT: &str = r#"
new= pid= bad=0
trap 'if [ -n "$pid" ]; then kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; fi
  if [ -n "$new" ]; then rm -rf -- "$new"; fi; exit 143' TERM
echo "@terrust:pid $$"
while [ $# -gt 1 ]; do
  if [ -e "$2" ] || [ -L "$2" ]; then
    if [ "${1##*/}" != "${2##*/}" ]; then echo "$2 already exists"; bad=1; shift 2; continue; fi
    cp -a -- "$1" "${2%/*}/" & pid=$!
  else
    new=$2
    cp -a -- "$1" "$2" & pid=$!
  fi
  wait "$pid" || bad=1
  new= pid=
  echo "@terrust:done"
  shift 2
done
exit $bad
"#;

/// Servers refuse a single command longer than about 128 KB, so long lists are
/// copied in rounds.
const COPY_ROUND: usize = 40 * 1024;

fn copy_rounds(items: &[CopyItem]) -> Vec<&[CopyItem]> {
    let mut rounds = Vec::new();
    let (mut start, mut size) = (0, 0);
    for (i, item) in items.iter().enumerate() {
        let len = item.from.len() + item.to.len();
        if i > start && size + len > COPY_ROUND {
            rounds.push(&items[start..i]);
            (start, size) = (i, 0);
        }
        size += len;
    }
    if start < items.len() {
        rounds.push(&items[start..]);
    }
    rounds
}

/// Copy files and folders on the server with its own `cp`, however long that
/// takes. Returns false if it was stopped.
pub async fn copy_remote(
    app: &AppHandle,
    remote: &Remote,
    items: &[CopyItem],
    stop: &CancellationToken,
    progress: &(dyn Fn(usize) + Sync),
) -> Result<bool> {
    for item in items {
        // Relative paths would depend on where the shell happens to start.
        if !item.from.starts_with('/') || !item.to.starts_with('/') {
            return Err(Error::msg("Only full paths can be copied"));
        }
        if item.to == item.from || item.to.starts_with(&format!("{}/", item.from)) {
            return Err(Error::msg(format!(
                "{} can't be copied into itself",
                item.from
            )));
        }
    }
    let mut done = 0;
    let mut problems: Vec<String> = Vec::new();
    let mut failed = false;
    for round in copy_rounds(items) {
        if stop.is_cancelled() {
            return Ok(false);
        }
        let args: Vec<String> = round
            .iter()
            .flat_map(|i| [shell_quote(&i.from), shell_quote(&i.to)])
            .collect();
        let script = format!("set -- {}\n{COPY_SCRIPT}", args.join(" "));
        let (mut channel, mut buffer, mut code) = remote.start(app, &script).await?;
        let _ = channel.eof().await;
        let mut pid = None;
        let mut stopping = false;
        loop {
            while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                let line = String::from_utf8_lossy(&buffer.drain(..=end).collect::<Vec<u8>>())
                    .trim()
                    .to_string();
                if let Some(id) = line.strip_prefix("@terrust:pid ") {
                    pid = id.parse::<u32>().ok();
                } else if line == "@terrust:done" {
                    done += 1;
                    progress(done);
                } else if !line.is_empty() && problems.len() < 5 {
                    problems.push(line);
                }
            }
            if code.is_some() {
                break;
            }
            tokio::select! {
                message = channel.wait() => match message {
                    Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                        buffer.extend_from_slice(&data);
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
                    Some(_) => {}
                    None => break,
                },
                _ = stop.cancelled(), if !stopping && pid.is_some() => {
                    stopping = true;
                    let argv = ["kill".to_string(), pid.unwrap_or_default().to_string()];
                    remote.run(app, "/", &argv).await?;
                }
            }
        }
        if stopping {
            return Ok(false);
        }
        match code {
            Some(0) => {}
            Some(_) => failed = true,
            None => {
                return Err(Error::msg(
                    "The connection was lost while copying. The server may still be finishing the item it was on.",
                ))
            }
        }
    }
    if failed {
        // What is left without a line break is part of the message too.
        return Err(Error::msg(if problems.is_empty() {
            "Some items could not be copied".to_string()
        } else {
            format!("Some items could not be copied: {}", problems.join("; "))
        }));
    }
    Ok(true)
}

/// Resolve "name" or a number to an id using the server's user or group list.
fn resolve_id(map: &HashMap<u32, String>, value: &str, what: &str) -> Result<u32> {
    let value = value.trim();
    if let Ok(id) = value.parse() {
        return Ok(id);
    }
    map.iter()
        .find(|(_, name)| name.as_str() == value)
        .map(|(id, _)| *id)
        .ok_or_else(|| Error::msg(format!("There is no {what} called “{value}” on the server")))
}

/// Change permissions and/or ownership, optionally for everything inside a folder.
pub async fn set_attributes(
    remote: &Remote,
    paths: &[String],
    mode: Option<u32>,
    owner: Option<String>,
    group: Option<String>,
    recursive: bool,
) -> Result<()> {
    let (users, groups) = remote.names().await;
    let uid = owner
        .filter(|s| !s.trim().is_empty())
        .map(|o| resolve_id(users, &o, "user"))
        .transpose()?;
    let gid = group
        .filter(|s| !s.trim().is_empty())
        .map(|g| resolve_id(groups, &g, "group"))
        .transpose()?;

    let apply = |path: String| async move {
        let current = remote.sftp.symlink_metadata(path.as_str()).await?;
        let mut attrs = FileAttributes::empty();
        if let Some(mode) = mode {
            attrs.permissions = Some(mode & 0o7777);
        }
        if uid.is_some() || gid.is_some() {
            // SFTP sets owner and group together; keep whichever wasn't changed.
            attrs.uid = uid.or(current.uid);
            attrs.gid = gid.or(current.gid);
        }
        remote
            .sftp
            .set_metadata(path.as_str(), attrs)
            .await
            .map_err(|e| Error::msg(format!("Could not change {path}: {e}")))?;
        Ok::<bool, Error>(current.is_dir())
    };

    for path in paths {
        let is_dir = apply(path.clone()).await?;
        if !(recursive && is_dir) {
            continue;
        }
        let mut stack = vec![path.clone()];
        while let Some(dir) = stack.pop() {
            for item in remote.sftp.read_dir(dir.as_str()).await? {
                let child = join_remote(&dir, &item.file_name());
                let meta = item.metadata();
                if meta.is_symlink() {
                    continue;
                }
                apply(child.clone()).await?;
                if meta.is_dir() {
                    stack.push(child);
                }
            }
        }
    }
    Ok(())
}

// ---- preview ------------------------------------------------------------------

const PREVIEW_TEXT_LIMIT: usize = 512 * 1024;
const PREVIEW_IMAGE_LIMIT: u64 = 12 * 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// "text" | "image" | "binary" | "too-large"
    pub kind: String,
    pub text: String,
    pub data_url: String,
    pub size: u64,
    pub truncated: bool,
}

fn image_type(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

fn build_preview(path: &str, size: u64, bytes: Vec<u8>, complete: bool) -> Preview {
    if let Some(mime) = image_type(path) {
        if complete {
            let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
            return Preview {
                kind: "image".into(),
                text: String::new(),
                data_url: format!("data:{mime};base64,{data}"),
                size,
                truncated: false,
            };
        }
        return Preview {
            kind: "too-large".into(),
            text: String::new(),
            data_url: String::new(),
            size,
            truncated: true,
        };
    }
    // Text is anything without NUL bytes in what was read.
    let sample = &bytes[..bytes.len().min(PREVIEW_TEXT_LIMIT)];
    if sample.contains(&0) {
        return Preview {
            kind: "binary".into(),
            text: String::new(),
            data_url: String::new(),
            size,
            truncated: false,
        };
    }
    Preview {
        kind: "text".into(),
        text: String::from_utf8_lossy(sample).into_owned(),
        data_url: String::new(),
        size,
        truncated: size > sample.len() as u64,
    }
}

fn read_limit(path: &str, size: u64) -> u64 {
    if image_type(path).is_some() && size <= PREVIEW_IMAGE_LIMIT {
        size
    } else {
        PREVIEW_TEXT_LIMIT as u64
    }
}

pub async fn preview_remote(remote: &Remote, path: &str) -> Result<Preview> {
    let size = remote.sftp.metadata(path).await?.size.unwrap_or(0);
    let limit = read_limit(path, size);
    let file = remote.sftp.open(path).await?;
    let mut bytes = Vec::new();
    file.take(limit).read_to_end(&mut bytes).await?;
    Ok(build_preview(path, size, bytes, size <= limit))
}

pub fn preview_local(path: &str) -> Result<Preview> {
    use std::io::Read;
    let size = std::fs::metadata(path)?.len();
    let limit = read_limit(path, size);
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit)
        .read_to_end(&mut bytes)?;
    Ok(build_preview(path, size, bytes, size <= limit))
}

// ---- local ------------------------------------------------------------------

pub fn list_local(path: &str) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(path)? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        let Ok(link_meta) = item.metadata() else {
            continue;
        };
        let is_symlink = link_meta.file_type().is_symlink();
        // Follow links for the directory check; fall back to the link itself if it dangles.
        let meta = if is_symlink {
            std::fs::metadata(item.path()).unwrap_or(link_meta)
        } else {
            link_meta
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        #[cfg(unix)]
        let (perms, mode) = {
            use std::os::unix::fs::PermissionsExt;
            let mode = meta.permissions().mode();
            (mode_string(mode), mode & 0o7777)
        };
        #[cfg(not(unix))]
        let (perms, mode) = (String::new(), 0);
        entries.push(Entry {
            name,
            path: item.path().to_string_lossy().into_owned(),
            is_dir: meta.is_dir(),
            is_symlink,
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified,
            perms,
            mode,
            owner: String::new(),
            group: String::new(),
            uid: None,
            gid: None,
        });
    }
    Ok(entries)
}

/// Top-level places to start from: drive letters on Windows, `/` elsewhere.
pub fn local_roots() -> Vec<String> {
    #[cfg(windows)]
    {
        (b'A'..=b'Z')
            .map(|c| format!("{}:\\", c as char))
            .filter(|d| Path::new(d).exists())
            .collect()
    }
    #[cfg(not(windows))]
    {
        vec!["/".to_string()]
    }
}

pub fn remove_local(path: &str) -> Result<()> {
    let p = Path::new(path);
    let meta = std::fs::symlink_metadata(p)?;
    if meta.is_dir() {
        std::fs::remove_dir_all(p)?;
    } else {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

/// Copy a local file or folder tree. Existing files are overwritten and
/// existing folders merged into.
pub fn copy_local(from: &Path, to: &Path) -> Result<()> {
    if to.starts_with(from) {
        return Err(Error::msg("a folder can't be copied into itself"));
    }
    let kind = std::fs::symlink_metadata(from)?.file_type();
    if kind.is_symlink() {
        #[cfg(unix)]
        return Ok(std::os::unix::fs::symlink(std::fs::read_link(from)?, to)?);
        // Making links needs special rights on Windows, so copy a linked file
        // itself; linked folders are left out rather than followed.
        #[cfg(not(unix))]
        if std::fs::metadata(from)?.is_dir() {
            return Ok(());
        }
    }
    if kind.is_dir() {
        if !to.is_dir() {
            std::fs::create_dir(to)?;
        }
        for item in std::fs::read_dir(from)? {
            let item = item?;
            copy_local(&item.path(), &to.join(item.file_name()))?;
        }
    } else {
        std::fs::copy(from, to)?;
    }
    Ok(())
}

// ---- built-in editor ------------------------------------------------------------

const EDIT_LIMIT: u64 = 10 * 1024 * 1024;

/// Marks a save refused because the file changed since it was opened.
pub const FILE_CHANGED: &str = "FILE_CHANGED";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextFile {
    pub text: String,
    /// Seconds since the epoch, to notice changes made elsewhere before saving.
    pub mtime: u64,
    pub size: u64,
}

fn decode_text(path: &str, bytes: Vec<u8>) -> Result<String> {
    if bytes.contains(&0) {
        return Err(Error::msg(format!(
            "{path} looks like a binary file, so it can't be edited as text"
        )));
    }
    String::from_utf8(bytes).map_err(|_| {
        Error::msg(format!(
            "{path} isn't UTF-8 text, so it can't be edited safely"
        ))
    })
}

fn too_big(path: &str, size: u64) -> Result<()> {
    if size > EDIT_LIMIT {
        return Err(Error::msg(format!(
            "{path} is larger than 10 MB — download it to edit it instead"
        )));
    }
    Ok(())
}

pub async fn read_text_remote(remote: &Remote, path: &str) -> Result<TextFile> {
    let meta = remote.sftp.metadata(path).await?;
    let size = meta.size.unwrap_or(0);
    too_big(path, size)?;
    let mut bytes = Vec::new();
    remote
        .sftp
        .open(path)
        .await?
        .read_to_end(&mut bytes)
        .await?;
    Ok(TextFile {
        text: decode_text(path, bytes)?,
        mtime: meta.mtime.unwrap_or(0) as u64,
        size,
    })
}

/// Save text to a server file and return its new modification time. With
/// `expected`, refuses (FILE_CHANGED) if the file was modified in the meantime.
pub async fn write_text_remote(
    remote: &Remote,
    path: &str,
    text: &str,
    expected: Option<u64>,
) -> Result<u64> {
    use tokio::io::AsyncWriteExt;
    if let Some(expected) = expected {
        if let Ok(meta) = remote.sftp.metadata(path).await {
            if meta.mtime.unwrap_or(0) as u64 != expected {
                return Err(Error::msg(format!(
                    "{FILE_CHANGED}: {path} was changed on the server after you opened it"
                )));
            }
        }
    }
    // Truncating an existing file keeps its owner and permissions.
    let mut file = remote.sftp.create(path).await?;
    file.write_all(text.as_bytes()).await?;
    file.shutdown().await?;
    Ok(remote.sftp.metadata(path).await?.mtime.unwrap_or(0) as u64)
}

fn local_mtime(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn read_text_local(path: &str) -> Result<TextFile> {
    let meta = std::fs::metadata(path)?;
    too_big(path, meta.len())?;
    let bytes = std::fs::read(path)?;
    Ok(TextFile {
        text: decode_text(path, bytes)?,
        mtime: local_mtime(&meta),
        size: meta.len(),
    })
}

pub fn write_text_local(path: &str, text: &str, expected: Option<u64>) -> Result<u64> {
    if let (Some(expected), Ok(meta)) = (expected, std::fs::metadata(path)) {
        if local_mtime(&meta) != expected {
            return Err(Error::msg(format!(
                "{FILE_CHANGED}: {path} was changed by another program after you opened it"
            )));
        }
    }
    std::fs::write(path, text)?;
    Ok(local_mtime(&std::fs::metadata(path)?))
}

// ---- search and folder comparison ---------------------------------------------

/// Find files under `dir` by name (case-insensitive) or, with `content`, by
/// text inside them. At most 500 results.
pub async fn search_remote(
    app: &AppHandle,
    remote: &Remote,
    dir: &str,
    query: &str,
    content: bool,
) -> Result<Vec<String>> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    let argv: Vec<String> = if content {
        [
            "grep",
            "-rIl",
            "--exclude-dir=.git",
            "--exclude-dir=node_modules",
            "-i",
            "-F",
            "--",
            query,
            ".",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    } else {
        [
            "find",
            ".",
            "-path",
            "*/.git",
            "-prune",
            "-o",
            "-path",
            "*/node_modules",
            "-prune",
            "-o",
            "-iname",
        ]
        .iter()
        .map(|s| s.to_string())
        .chain([format!("*{query}*"), "-print".to_string()])
        .collect()
    };
    let (_, out) = remote.run(app, dir, &argv).await?;
    Ok(out
        .lines()
        .filter(|l| l.starts_with("./") && l.len() > 2)
        .take(500)
        .map(|l| join_remote(dir, &l[2..]))
        .collect())
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TreeFile {
    /// Path relative to the folder being compared, with "/" separators.
    pub rel: String,
    pub size: u64,
    pub mtime: u64,
}

const TREE_LIMIT: usize = 20_000;

/// Every file below a server folder (symlinks and special files skipped).
pub async fn tree_remote(remote: &Remote, dir: &str) -> Result<Vec<TreeFile>> {
    let mut out = Vec::new();
    let mut stack = vec![String::new()];
    while let Some(rel_dir) = stack.pop() {
        let full = if rel_dir.is_empty() {
            dir.to_string()
        } else {
            join_remote(dir, &rel_dir)
        };
        for item in remote.sftp.read_dir(full.as_str()).await? {
            let name = item.file_name();
            // Names that can't exist on this computer (or would escape the
            // folder) are left out of the comparison.
            if !safe_local_name(&name) {
                continue;
            }
            let rel = if rel_dir.is_empty() {
                name.clone()
            } else {
                format!("{rel_dir}/{name}")
            };
            let meta = item.metadata();
            if meta.is_dir() {
                stack.push(rel);
            } else if meta.is_regular() {
                out.push(TreeFile {
                    rel,
                    size: meta.size.unwrap_or(0),
                    mtime: meta.mtime.unwrap_or(0) as u64,
                });
            }
            if out.len() >= TREE_LIMIT {
                return Err(Error::msg(
                    "This folder has more than 20,000 files — compare a smaller folder",
                ));
            }
        }
    }
    Ok(out)
}

pub fn tree_local(dir: &str) -> Result<Vec<TreeFile>> {
    let mut out = Vec::new();
    let root = Path::new(dir);
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        for item in std::fs::read_dir(&folder)?.flatten() {
            let Ok(meta) = item.metadata() else { continue };
            let path = item.path();
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                out.push(TreeFile {
                    rel,
                    size: meta.len(),
                    mtime,
                });
            }
            if out.len() >= TREE_LIMIT {
                return Err(Error::msg(
                    "This folder has more than 20,000 files — compare a smaller folder",
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_copies_are_split_into_rounds_without_losing_items() {
        let items: Vec<CopyItem> = (0..2000)
            .map(|i| CopyItem {
                from: format!("/srv/data/{i:0>60}"),
                to: format!("/srv/backup/{i:0>60}"),
            })
            .collect();
        let rounds = copy_rounds(&items);
        assert!(rounds.len() > 1);
        let back: Vec<&str> = rounds
            .iter()
            .flat_map(|r| r.iter().map(|i| i.from.as_str()))
            .collect();
        let all: Vec<&str> = items.iter().map(|i| i.from.as_str()).collect();
        assert_eq!(back, all);
        assert!(copy_rounds(&[]).is_empty());
    }

    #[test]
    fn copying_a_local_folder_merges_and_refuses_itself() {
        let root = std::env::temp_dir().join(format!("terrust-test-{}", uuid::Uuid::new_v4()));
        let (from, to) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(from.join("deep")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(from.join("deep/x.txt"), "new").unwrap();
        std::fs::write(to.join("kept.txt"), "kept").unwrap();
        copy_local(&from, &to).unwrap();
        assert_eq!(
            std::fs::read_to_string(to.join("deep/x.txt")).unwrap(),
            "new"
        );
        assert!(to.join("kept.txt").exists());
        assert!(copy_local(&from, &from.join("deep/again")).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
