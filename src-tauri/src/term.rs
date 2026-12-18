//! Terminal sessions: SSH shells and local shells behind one interface.
//!
//! A session is owned by the backend, not by a window. Output is kept in a
//! bounded scrollback buffer so a tab can be moved to another window (or
//! re-attached after a reload) and repaint what was on screen.

use crate::error::{Error, Result};
use crate::ssh;
use crate::store::{self, Profile};
use parking_lot::Mutex;
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use russh::ChannelMsg;
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Emitter};
use tokio::sync::mpsc;

const SCROLLBACK_LIMIT: usize = 512 * 1024;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TermInfo {
    pub id: String,
    /// "ssh" | "local"
    pub kind: String,
    pub profile_id: Option<String>,
    pub title: String,
    pub alive: bool,
}

struct Output {
    scrollback: Vec<u8>,
    sink: Option<Channel<InvokeResponseBody>>,
    /// Session recording: plain text, terminal control codes removed.
    record: Option<Recorder>,
}

/// Writes terminal output to a file without escape sequences or carriage returns.
struct Recorder {
    file: std::io::BufWriter<std::fs::File>,
    /// 0 normal, 1 after ESC, 2 in a CSI sequence, 3 in an OSC string.
    state: u8,
}

impl Recorder {
    fn write(&mut self, bytes: &[u8]) {
        let mut out = Vec::with_capacity(bytes.len());
        for &b in bytes {
            match self.state {
                0 => match b {
                    0x1b => self.state = 1,
                    b'\r' | 0x07 => {}
                    0x08 => {
                        out.pop();
                    }
                    _ => out.push(b),
                },
                1 => {
                    self.state = match b {
                        b'[' => 2,
                        b']' => 3,
                        _ => 0,
                    }
                }
                2 => {
                    if (0x40..=0x7e).contains(&b) {
                        self.state = 0;
                    }
                }
                _ => {
                    if b == 0x07 {
                        self.state = 0;
                    } else if b == 0x1b {
                        self.state = 1;
                    }
                }
            }
        }
        let _ = self.file.write_all(&out);
        let _ = self.file.flush();
    }
}

enum Cmd {
    Write(Vec<u8>),
    Resize(u16, u16),
    Close,
}

struct LocalPty {
    writer: Box<dyn Write + Send>,
    master: Option<Box<dyn MasterPty + Send>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

enum Backend {
    Ssh(mpsc::UnboundedSender<Cmd>),
    Local(Mutex<LocalPty>),
}

pub struct Session {
    info: Mutex<TermInfo>,
    output: Mutex<Output>,
    backend: Backend,
}

impl Session {
    fn push(&self, bytes: &[u8]) {
        let mut out = self.output.lock();
        out.scrollback.extend_from_slice(bytes);
        if out.scrollback.len() > SCROLLBACK_LIMIT {
            let cut = out.scrollback.len() - SCROLLBACK_LIMIT / 2;
            out.scrollback.drain(..cut);
        }
        if let Some(sink) = &out.sink {
            let _ = sink.send(InvokeResponseBody::Raw(bytes.to_vec()));
        }
        if let Some(rec) = &mut out.record {
            rec.write(bytes);
        }
    }

    fn note(&self, text: &str) {
        self.push(format!("\x1b[2m{text}\x1b[0m\r\n").as_bytes());
    }

    fn fail(&self, text: &str) {
        self.push(format!("\r\n\x1b[31m{text}\x1b[0m\r\n").as_bytes());
    }
}

#[derive(Default)]
pub struct Terminals {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
}

impl Terminals {
    fn get(&self, id: &str) -> Result<Arc<Session>> {
        self.sessions
            .lock()
            .get(id)
            .cloned()
            .ok_or_else(|| Error::msg("This terminal session has ended"))
    }

    pub fn info(&self, id: &str) -> Result<TermInfo> {
        Ok(self.get(id)?.info.lock().clone())
    }

    /// Point the session's output at a window. The scrollback is replayed
    /// through the same channel first, so nothing is lost or reordered.
    pub fn attach(&self, id: &str, sink: Channel<InvokeResponseBody>) -> Result<TermInfo> {
        let session = self.get(id)?;
        let mut out = session.output.lock();
        if !out.scrollback.is_empty() {
            let _ = sink.send(InvokeResponseBody::Raw(out.scrollback.clone()));
        }
        out.sink = Some(sink);
        let info = session.info.lock().clone();
        Ok(info)
    }

    /// Start writing everything the terminal shows to `path` (appending).
    pub fn record_start(&self, id: &str, path: &str) -> Result<()> {
        let session = self.get(id)?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        let mut rec = Recorder {
            file: std::io::BufWriter::new(file),
            state: 0,
        };
        let title = session.info.lock().title.clone();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        rec.write(
            format!("\n===== Terrust recording of {title} — started (unix time {stamp}) =====\n")
                .as_bytes(),
        );
        session.output.lock().record = Some(rec);
        Ok(())
    }

    pub fn record_stop(&self, id: &str) -> Result<()> {
        let session = self.get(id)?;
        if let Some(mut rec) = session.output.lock().record.take() {
            rec.write(b"\n===== recording stopped =====\n");
        }
        Ok(())
    }

    pub fn write(&self, id: &str, data: &[u8]) -> Result<()> {
        let session = self.get(id)?;
        match &session.backend {
            Backend::Ssh(tx) => {
                let _ = tx.send(Cmd::Write(data.to_vec()));
            }
            Backend::Local(pty) => {
                let mut pty = pty.lock();
                pty.writer.write_all(data)?;
                pty.writer.flush()?;
            }
        }
        Ok(())
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<()> {
        let session = self.get(id)?;
        match &session.backend {
            Backend::Ssh(tx) => {
                let _ = tx.send(Cmd::Resize(cols, rows));
            }
            Backend::Local(pty) => {
                if let Some(master) = &pty.lock().master {
                    let _ = master.resize(size(cols, rows));
                }
            }
        }
        Ok(())
    }

    pub fn close(&self, id: &str) {
        if let Some(session) = self.sessions.lock().remove(id) {
            match &session.backend {
                Backend::Ssh(tx) => {
                    let _ = tx.send(Cmd::Close);
                }
                Backend::Local(pty) => {
                    let mut pty = pty.lock();
                    let _ = pty.killer.kill();
                    pty.master = None;
                }
            }
        }
    }

    /// `initial` is typed into the shell once it is ready (after any automatic
    /// `sudo -su`); a sudo password prompt right after it is answered too.
    pub fn open_ssh(
        self: &Arc<Self>,
        app: &AppHandle,
        profile: Profile,
        cols: u16,
        rows: u16,
        initial: Option<String>,
    ) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = mpsc::unbounded_channel();
        let session = Arc::new(Session {
            info: Mutex::new(TermInfo {
                id: id.clone(),
                kind: "ssh".into(),
                profile_id: Some(profile.id.clone()),
                title: profile.label(),
                alive: true,
            }),
            output: Mutex::new(Output {
                scrollback: Vec::new(),
                sink: None,
                record: None,
            }),
            backend: Backend::Ssh(tx),
        });
        self.sessions.lock().insert(id.clone(), session.clone());

        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let result = run_ssh(&app, &session, &profile, cols, rows, rx, initial).await;
            match result {
                Ok(()) => session.note("\r\n[Connection closed]"),
                Err(e) => session.fail(&e.to_string()),
            }
            finish(&app, &session);
        });
        id
    }

    pub fn open_local(self: &Arc<Self>, app: &AppHandle, cols: u16, rows: u16) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|e| Error::msg(format!("Could not open a terminal: {e}")))?;

        let (program, title) = default_shell();
        let mut cmd = CommandBuilder::new(&program);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        if let Some(home) = dirs::home_dir() {
            cmd.cwd(home);
        }
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| Error::msg(format!("Could not start {program}: {e}")))?;
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| Error::msg(e.to_string()))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| Error::msg(e.to_string()))?;
        let killer = child.clone_killer();

        let session = Arc::new(Session {
            info: Mutex::new(TermInfo {
                id: id.clone(),
                kind: "local".into(),
                profile_id: None,
                title,
                alive: true,
            }),
            output: Mutex::new(Output {
                scrollback: Vec::new(),
                sink: None,
                record: None,
            }),
            backend: Backend::Local(Mutex::new(LocalPty {
                writer,
                master: Some(pair.master),
                killer,
            })),
        });
        self.sessions.lock().insert(id.clone(), session.clone());

        let reader_session = session.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => reader_session.push(&buf[..n]),
                }
            }
        });

        let app = app.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            // Let the reader drain what the shell printed on its way out.
            std::thread::sleep(Duration::from_millis(120));
            session.note("\r\n[Process exited]");
            if let Backend::Local(pty) = &session.backend {
                // ConPTY only signals end-of-file once the master is gone.
                pty.lock().master = None;
            }
            finish(&app, &session);
        });
        Ok(id)
    }
}

fn finish(app: &AppHandle, session: &Session) {
    let id = {
        let mut info = session.info.lock();
        info.alive = false;
        info.id.clone()
    };
    let _ = app.emit("term:exit", id);
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(2),
        cols: cols.max(2),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn default_shell() -> (String, String) {
    #[cfg(windows)]
    {
        let on_path = |exe: &str| {
            std::env::var_os("PATH")
                .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(exe).is_file()))
                .unwrap_or(false)
        };
        if on_path("pwsh.exe") {
            ("pwsh.exe".into(), "PowerShell".into())
        } else {
            ("powershell.exe".into(), "PowerShell".into())
        }
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        let name = shell.rsplit('/').next().unwrap_or("shell").to_string();
        (shell, name)
    }
}

/// True when the output ends in an unanswered "…password…:" line. Checking
/// only the last line keeps a login banner that mentions passwords from
/// triggering it, which would type the password into the shell.
fn is_password_prompt(data: &[u8]) -> bool {
    let text = String::from_utf8_lossy(data).to_lowercase();
    let last = text.rsplit(['\n', '\r']).next().unwrap_or("").trim_end();
    last.contains("password") && last.ends_with(':')
}

/// Where the automatic `sudo -su` is up to.
enum Sudo {
    Off,
    /// Waiting for the login shell to print something before typing.
    WaitShell,
    /// Command sent; watching for the password prompt until the deadline.
    WaitPrompt(Instant),
}

/// How one SSH connection of a terminal ended.
enum End {
    /// The tab was closed.
    Closed,
    /// The remote shell exited (`exit`, logout).
    Exited,
    /// The connection dropped.
    Lost(String),
}

const MAX_RETRIES: u32 = 12;

/// Runs a terminal's SSH session, reconnecting when an established connection
/// drops. A first connection that fails is reported and not retried.
async fn run_ssh(
    app: &AppHandle,
    session: &Arc<Session>,
    profile: &Profile,
    cols: u16,
    rows: u16,
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    initial: Option<String>,
) -> Result<()> {
    let mut size_now = (cols, rows);
    let mut connected_once = false;
    let mut failures = 0u32;
    loop {
        let mut connected = false;
        let started = Instant::now();
        let reason = match ssh_once(
            app,
            session,
            profile,
            &mut size_now,
            &mut rx,
            &mut connected,
            initial.clone(),
        )
        .await
        {
            Ok(End::Closed) | Ok(End::Exited) => return Ok(()),
            Ok(End::Lost(reason)) => reason,
            Err(e) if connected_once => e.to_string(),
            Err(e) => return Err(e),
        };
        connected_once |= connected;
        // A session that drops right after connecting counts as a failure, so a
        // server that accepts and immediately disconnects doesn't loop forever.
        failures = if connected && started.elapsed() > Duration::from_secs(15) {
            1
        } else {
            failures + 1
        };
        if failures > MAX_RETRIES {
            return Err(Error::msg(format!("Gave up reconnecting: {reason}")));
        }

        let delay = Duration::from_secs((1u64 << failures.min(5)).min(30));
        session.push(
            format!(
                "\r\n\x1b[33m[Connection lost: {reason}]\x1b[0m\r\n\x1b[2mReconnecting in {}s — press any key to try now.\x1b[0m\r\n",
                delay.as_secs()
            )
            .as_bytes(),
        );
        let wait = tokio::time::sleep(delay);
        tokio::pin!(wait);
        loop {
            tokio::select! {
                _ = &mut wait => break,
                cmd = rx.recv() => match cmd {
                    Some(Cmd::Resize(c, r)) => size_now = (c, r),
                    Some(Cmd::Write(_)) => break,
                    Some(Cmd::Close) | None => return Ok(()),
                }
            }
        }
    }
}

async fn ssh_once(
    app: &AppHandle,
    session: &Arc<Session>,
    profile: &Profile,
    size_now: &mut (u16, u16),
    rx: &mut mpsc::UnboundedReceiver<Cmd>,
    connected: &mut bool,
    mut initial: Option<String>,
) -> Result<End> {
    let status_session = session.clone();
    let status = move |text: &str| status_session.note(text);

    // Stay responsive to the tab being closed while the connection is still
    // being set up (slow host, unanswered host key question).
    let connecting = ssh::connect(app, profile, &status);
    tokio::pin!(connecting);
    let conn = loop {
        tokio::select! {
            r = &mut connecting => break r?,
            cmd = rx.recv() => match cmd {
                Some(Cmd::Resize(c, r)) => *size_now = (c, r),
                Some(Cmd::Write(_)) => {}
                Some(Cmd::Close) | None => return Ok(End::Closed),
            }
        }
    };

    let mut channel = conn.handle.channel_open_session().await?;
    channel
        .request_pty(
            true,
            "xterm-256color",
            size_now.0 as u32,
            size_now.1 as u32,
            0,
            0,
            &[],
        )
        .await?;
    channel.request_shell(true).await?;
    *connected = true;

    let mut sudo = if profile.sudo && store::valid_unix_name(profile.sudo_user()) {
        Sudo::WaitShell
    } else {
        Sudo::Off
    };
    let mut exited = false;
    let lost = |e: russh::Error| End::Lost(e.to_string());

    loop {
        tokio::select! {
            msg = channel.wait() => {
                let Some(msg) = msg else { break };
                match msg {
                    ChannelMsg::Data { data } => {
                        session.push(&data);
                        match sudo {
                            Sudo::WaitShell => {
                                let cmd = format!("sudo -su {}\n", profile.sudo_user());
                                if let Err(e) = channel.data(cmd.as_bytes()).await { return Ok(lost(e)) }
                                sudo = Sudo::WaitPrompt(Instant::now() + Duration::from_secs(10));
                            }
                            Sudo::WaitPrompt(deadline) => {
                                if Instant::now() > deadline {
                                    sudo = Sudo::Off;
                                } else if is_password_prompt(&data) {
                                    // Without a saved password the prompt is simply left for the user.
                                    if let Some(pw) = &conn.password {
                                        if let Err(e) = channel.data(format!("{pw}\n").as_bytes()).await { return Ok(lost(e)) }
                                    }
                                    sudo = Sudo::Off;
                                }
                            }
                            Sudo::Off => {
                                // The shell is talking and any sudo is done: run the startup command.
                                if let Some(cmd) = initial.take() {
                                    if let Err(e) = channel.data(format!("{cmd}\n").as_bytes()).await { return Ok(lost(e)) }
                                    if cmd.starts_with("sudo ") {
                                        sudo = Sudo::WaitPrompt(Instant::now() + Duration::from_secs(10));
                                    }
                                }
                            }
                        }
                    }
                    ChannelMsg::ExtendedData { data, .. } => session.push(&data),
                    ChannelMsg::ExitStatus { .. } | ChannelMsg::ExitSignal { .. } => exited = true,
                    ChannelMsg::Close => break,
                    _ => {}
                }
            }
            cmd = rx.recv() => match cmd {
                Some(Cmd::Write(bytes)) => {
                    if let Err(e) = channel.data(&bytes[..]).await { return Ok(lost(e)) }
                }
                Some(Cmd::Resize(c, r)) => {
                    *size_now = (c, r);
                    let _ = channel.window_change(c as u32, r as u32, 0, 0).await;
                }
                Some(Cmd::Close) | None => {
                    let _ = channel.close().await;
                    let _ = conn.handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
                    return Ok(End::Closed);
                }
            }
        }
    }

    // The channel is gone. If the shell said it exited, or the connection
    // itself is still up, the session ended normally.
    if exited || !conn.is_closed() {
        Ok(End::Exited)
    } else {
        Ok(End::Lost("the server stopped responding".into()))
    }
}
