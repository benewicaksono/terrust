//! Editing server files in a local editor. The file is downloaded to a temp
//! folder, opened, and uploaded again every time it is saved.

use crate::error::{Error, Result};
use crate::files::{Browsers, Remote};
use crate::ssh;
use crate::store;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    name: String,
    remote: String,
    ok: bool,
    error: Option<String>,
}

/// How long a file keeps being watched for saves.
const WATCH_FOR: Duration = Duration::from_secs(12 * 60 * 60);

pub async fn open(
    app: &AppHandle,
    browsers: &Browsers,
    fs_id: &str,
    profile_id: &str,
    remote_path: &str,
    editor: &str,
) -> Result<String> {
    let remote = browsers.get(fs_id)?;
    // The name comes from the server; make it safe to use as a local file name.
    let raw = remote_path.rsplit('/').next().unwrap_or("file");
    let mut name: String = raw
        .chars()
        .map(|c| {
            if matches!(c, '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*') || (c as u32) < 32 {
                '_'
            } else {
                c
            }
        })
        .collect();
    if name.is_empty() || name == "." || name == ".." {
        name = "file".into();
    }
    let dir = std::env::temp_dir()
        .join("terrust-edit")
        .join(&uuid::Uuid::new_v4().simple().to_string()[..8]);
    std::fs::create_dir_all(&dir)?;
    let local = dir.join(&name);

    let mut bytes = Vec::new();
    remote
        .sftp
        .open(remote_path)
        .await?
        .read_to_end(&mut bytes)
        .await?;
    std::fs::write(&local, &bytes)?;

    launch_editor(editor, &local)?;

    let watcher = Watcher {
        app: app.clone(),
        remote: Arc::downgrade(&remote),
        own: None,
        profile_id: profile_id.to_string(),
        remote_path: remote_path.to_string(),
        name,
        local: local.clone(),
    };
    tauri::async_runtime::spawn(watcher.run());
    Ok(local.to_string_lossy().into_owned())
}

struct Watcher {
    app: AppHandle,
    /// The file tab's session, while that tab is open.
    remote: Weak<Remote>,
    /// A connection of our own, once the tab's has gone.
    own: Option<Arc<Remote>>,
    profile_id: String,
    remote_path: String,
    name: String,
    local: PathBuf,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl Watcher {
    async fn run(mut self) {
        let started = Instant::now();
        let mut last = stamp(&self.local);
        while started.elapsed() < WATCH_FOR {
            tokio::time::sleep(Duration::from_millis(700)).await;
            let Some(now) = stamp(&self.local) else {
                return;
            };
            if Some(now) == last {
                continue;
            }
            // Editors often write in steps; wait until the file settles.
            tokio::time::sleep(Duration::from_millis(300)).await;
            if stamp(&self.local) != Some(now) {
                continue;
            }
            last = Some(now);
            let result = self.upload().await;
            let _ = self.app.emit(
                "edit:saved",
                Saved {
                    name: self.name.clone(),
                    remote: self.remote_path.clone(),
                    ok: result.is_ok(),
                    error: result.err().map(|e| e.to_string()),
                },
            );
        }
    }

    async fn session(&mut self) -> Result<Arc<Remote>> {
        if let Some(r) = self.remote.upgrade().filter(|r| !r.conn.is_closed()) {
            return Ok(r);
        }
        if let Some(r) = self.own.clone().filter(|r| !r.conn.is_closed()) {
            return Ok(r);
        }
        let profile = store::get(&self.profile_id)?;
        let conn = ssh::connect(&self.app, &profile, &|_| {}).await?;
        let sftp = ssh::open_sftp(&self.app, &conn, &profile).await?;
        let remote = Arc::new(Remote::new(sftp, conn));
        self.own = Some(remote.clone());
        Ok(remote)
    }

    async fn upload(&mut self) -> Result<()> {
        let bytes = std::fs::read(&self.local)?;
        let remote = self.session().await?;
        // Opening with truncate keeps the file's owner and permissions.
        let mut file = remote.sftp.create(self.remote_path.as_str()).await?;
        file.write_all(&bytes).await?;
        file.shutdown().await?;
        Ok(())
    }
}

// ---- launching programs -----------------------------------------------------

#[cfg(windows)]
fn shell(raw: String) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd")
        .raw_arg(raw)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| Error::msg(format!("Could not start the program: {e}")))
}

fn on_path(names: &[&str]) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| names.iter().any(|n| dir.join(n).is_file()))
        })
        .unwrap_or(false)
}

/// Open `file` in `editor`, or in VS Code / Notepad when none is set.
pub fn launch_editor(editor: &str, file: &Path) -> Result<()> {
    let file = file.to_string_lossy();
    let editor = editor.trim();
    #[cfg(windows)]
    {
        let program = if !editor.is_empty() {
            editor.to_string()
        } else if on_path(&["code.cmd", "code.exe"]) {
            "code".to_string()
        } else {
            "notepad".to_string()
        };
        shell(format!("/C {program} \"{file}\""))
    }
    #[cfg(not(windows))]
    {
        let mut cmd = if !editor.is_empty() {
            let mut parts = editor.split_whitespace();
            let mut c = std::process::Command::new(parts.next().unwrap_or("xdg-open"));
            c.args(parts);
            c
        } else if on_path(&["code"]) {
            std::process::Command::new("code")
        } else if cfg!(target_os = "macos") {
            let mut c = std::process::Command::new("open");
            c.arg("-t");
            c
        } else {
            std::process::Command::new("xdg-open")
        };
        cmd.arg(file.as_ref())
            .spawn()
            .map(|_| ())
            .map_err(|e| Error::msg(format!("Could not start the editor: {e}")))
    }
}

/// Open a local file with its default program.
pub fn open_default(path: &str) -> Result<()> {
    #[cfg(windows)]
    {
        shell(format!("/C start \"\" \"{path}\""))
    }
    #[cfg(not(windows))]
    {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        std::process::Command::new(opener)
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| Error::msg(e.to_string()))
    }
}

/// Show a file or folder in Explorer / Finder.
pub fn reveal(path: &str) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let arg = if Path::new(path).is_dir() {
            format!("\"{path}\"")
        } else {
            format!("/select,\"{path}\"")
        };
        std::process::Command::new("explorer")
            .raw_arg(arg)
            .spawn()
            .map(|_| ())
            .map_err(|e| Error::msg(e.to_string()))
    }
    #[cfg(not(windows))]
    {
        let (opener, target) = if cfg!(target_os = "macos") {
            ("open", path.to_string())
        } else {
            let p = Path::new(path);
            (
                "xdg-open",
                if p.is_dir() {
                    path.to_string()
                } else {
                    p.parent()
                        .map(|d| d.to_string_lossy().into_owned())
                        .unwrap_or_default()
                },
            )
        };
        std::process::Command::new(opener)
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| Error::msg(e.to_string()))
    }
}
