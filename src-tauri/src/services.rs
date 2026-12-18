//! Managing systemd services on a server: listing, actions, unit files and
//! the journal. Each Services tab has its own SSH connection.

use crate::error::{Error, Result};
use crate::ssh::{self, Connected};
use crate::store::{self, Profile};
use parking_lot::Mutex;
use russh::ChannelMsg;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::AppHandle;
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Unit {
    pub name: String,
    pub description: String,
    /// loaded | not-found | masked | …
    pub load: String,
    /// active | inactive | failed | activating | …
    pub active: String,
    /// running | exited | dead | …
    pub sub: String,
    /// enabled | disabled | static | masked | … ("" when there is no unit file)
    pub file_state: String,
}

struct Session {
    app: AppHandle,
    profile: Profile,
    conn: Connected,
    root: bool,
    /// None until needed; then the sudo password (Some(None) when sudo needs none).
    sudo: tokio::sync::Mutex<Option<Option<String>>>,
    /// Whether reading the journal needs sudo; worked out on first use.
    journal_sudo: tokio::sync::Mutex<Option<bool>>,
}

#[derive(Default)]
pub struct Services {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// follow id → (session id, stop). Shared with the stream tasks so they can
    /// remove themselves when the command ends.
    follows: Arc<Mutex<HashMap<String, (String, CancellationToken)>>>,
}

/// Unit names go into shell commands, so only systemd's own characters pass.
pub fn valid_unit(name: &str) -> bool {
    name.len() < 256
        && name.contains('.')
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | ':' | '-' | '\\'))
}

fn check_unit(name: &str) -> Result<()> {
    if valid_unit(name) {
        Ok(())
    } else {
        Err(Error::msg(format!("“{name}” is not a valid unit name")))
    }
}

const LONG: Duration = Duration::from_secs(120);

impl Session {
    async fn run(&self, cmd: &str) -> Result<(u32, String)> {
        ssh::exec_for(&self.conn.handle, cmd, None, LONG).await
    }

    /// Run as root: directly when logged in as root, else through sudo.
    async fn admin(&self, cmd: &str, input: &[u8]) -> Result<(u32, String)> {
        if self.root {
            return ssh::exec_for(&self.conn.handle, cmd, Some(input), LONG).await;
        }
        match self.sudo_mode("manage services").await? {
            None => {
                ssh::exec_for(
                    &self.conn.handle,
                    &format!("sudo -n {cmd}"),
                    Some(input),
                    LONG,
                )
                .await
            }
            Some(pw) => ssh::exec_sudo(&self.conn.handle, cmd, &pw, input, LONG).await,
        }
    }

    /// How sudo works here (None: no password needed), asking once. The lock
    /// is only held while finding out, not while commands run.
    async fn sudo_mode(&self, purpose: &str) -> Result<Option<String>> {
        let mut cached = self.sudo.lock().await;
        if cached.is_none() {
            *cached = Some(
                ssh::sudo_password(
                    &self.app,
                    &self.conn,
                    &self.profile.username,
                    "root",
                    purpose,
                )
                .await?,
            );
        }
        Ok(cached.as_ref().unwrap().clone())
    }

    /// Start a long-running command (as root when `sudo`) and return its channel
    /// plus any output that came while sudo was being answered.
    async fn start_channel(
        &self,
        cmd: &str,
        sudo: bool,
    ) -> Result<(russh::Channel<russh::client::Msg>, Vec<u8>)> {
        if sudo && !self.root {
            match self.sudo_mode("run this").await? {
                None => {
                    let channel = self.conn.handle.channel_open_session().await?;
                    channel.exec(true, format!("sudo -n {cmd}")).await?;
                    Ok((channel, Vec::new()))
                }
                Some(pw) => {
                    let (channel, early, _) =
                        ssh::sudo_channel(&self.conn.handle, cmd, &pw).await?;
                    Ok((channel, early))
                }
            }
        } else {
            let channel = self.conn.handle.channel_open_session().await?;
            channel.exec(true, cmd).await?;
            Ok((channel, Vec::new()))
        }
    }

    async fn admin_ok(&self, cmd: &str, input: &[u8]) -> Result<String> {
        let (code, out) = self.admin(cmd, input).await?;
        if code != 0 {
            return Err(Error::msg(if out.is_empty() {
                format!("The command failed (exit code {code})")
            } else {
                out
            }));
        }
        Ok(out)
    }

    /// The journal often hides other users' and system messages from
    /// ordinary accounts; use sudo for it when that's the case.
    async fn journal_needs_sudo(&self) -> Result<bool> {
        if self.root {
            return Ok(false);
        }
        let mut known = self.journal_sudo.lock().await;
        if let Some(v) = *known {
            return Ok(v);
        }
        let (_, out) = self
            .run("journalctl -n 1 --no-pager -q 2>&1 | head -c 2000")
            .await?;
        let restricted = out.contains("not seeing messages")
            || out.contains("No journal files")
            || out.contains("insufficient permissions")
            || out.contains("Permission denied");
        *known = Some(restricted);
        Ok(restricted)
    }
}

impl Services {
    fn get(&self, id: &str) -> Result<Arc<Session>> {
        let session = self
            .sessions
            .lock()
            .get(id)
            .cloned()
            .ok_or_else(|| Error::msg("SESSION_CLOSED: The services session is closed"))?;
        if session.conn.is_closed() {
            self.sessions.lock().remove(id);
            return Err(Error::msg(
                "SESSION_CLOSED: The connection to the server was lost",
            ));
        }
        Ok(session)
    }

    pub async fn open(
        &self,
        app: &AppHandle,
        profile_id: &str,
        require_systemd: bool,
    ) -> Result<String> {
        let profile = store::get(profile_id)?;
        let conn = ssh::connect(app, &profile, &|_| {}).await?;
        let (_, out) = ssh::exec(
            &conn.handle,
            "id -u; command -v systemctl >/dev/null && echo has-systemctl",
            None,
        )
        .await?;
        if require_systemd && !out.contains("has-systemctl") {
            return Err(Error::msg(
                "This server doesn't use systemd (systemctl was not found)",
            ));
        }
        let root = out.lines().next().map(str::trim) == Some("0");
        let id = uuid::Uuid::new_v4().to_string();
        self.sessions.lock().insert(
            id.clone(),
            Arc::new(Session {
                app: app.clone(),
                profile,
                conn,
                root,
                sudo: tokio::sync::Mutex::new(None),
                journal_sudo: tokio::sync::Mutex::new(None),
            }),
        );
        Ok(id)
    }

    pub fn close(&self, id: &str) {
        self.sessions.lock().remove(id);
        // Streams hold the connection open; stop the ones of this session.
        self.follows.lock().retain(|_, (session, stop)| {
            if session == id {
                stop.cancel();
                false
            } else {
                true
            }
        });
    }

    pub async fn list(&self, id: &str) -> Result<Vec<Unit>> {
        let s = self.get(id)?;
        let (_, out) = s
            .run("systemctl list-units --type=service --all --no-legend --no-pager --plain 2>/dev/null; \
                  echo '@@FILES@@'; \
                  systemctl list-unit-files --type=service --no-legend --no-pager 2>/dev/null")
            .await?;
        let (units_part, files_part) = out.split_once("@@FILES@@").unwrap_or((&out, ""));

        let mut states: HashMap<String, String> = HashMap::new();
        for line in files_part.lines() {
            let mut parts = line.split_whitespace();
            if let (Some(name), Some(state)) = (parts.next(), parts.next()) {
                states.insert(name.to_string(), state.to_string());
            }
        }

        let mut units: Vec<Unit> = Vec::new();
        for line in units_part.lines() {
            let line = line.trim_start_matches(['●', '*', ' ']);
            let mut parts = line.split_whitespace();
            let (Some(name), Some(load), Some(active), Some(sub)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if !name.ends_with(".service") {
                continue;
            }
            units.push(Unit {
                name: name.to_string(),
                description: parts.collect::<Vec<_>>().join(" "),
                load: load.to_string(),
                active: active.to_string(),
                sub: sub.to_string(),
                file_state: states.get(name).cloned().unwrap_or_default(),
            });
        }
        // Installed services that aren't loaded right now (disabled, never started).
        for (name, state) in &states {
            if name.contains("@.") || units.iter().any(|u| &u.name == name) {
                continue;
            }
            units.push(Unit {
                name: name.clone(),
                description: String::new(),
                load: if state == "masked" {
                    "masked".into()
                } else {
                    "not-loaded".into()
                },
                active: "inactive".into(),
                sub: "dead".into(),
                file_state: state.clone(),
            });
        }
        units.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(units)
    }

    pub async fn show(&self, id: &str, unit: &str) -> Result<HashMap<String, String>> {
        check_unit(unit)?;
        let s = self.get(id)?;
        let props = "Id,Description,LoadState,ActiveState,SubState,UnitFileState,UnitFilePreset,FragmentPath,DropInPaths,\
                     MainPID,ExecMainStartTimestamp,ActiveEnterTimestamp,InactiveEnterTimestamp,MemoryCurrent,CPUUsageNSec,\
                     TasksCurrent,NRestarts,Restart,User,Type,ExecStart,WorkingDirectory,Result,\
                     ActiveEnterTimestampMonotonic,InactiveEnterTimestampMonotonic,EnvironmentFiles";
        // Ages come from the server's uptime and monotonic stamps, so they
        // are right whatever time zone or clock the server has.
        let (_, out) = s
            .run(&format!("systemctl show '{unit}' --no-pager -p {props}; echo Uptime=$(cut -d' ' -f1 /proc/uptime)"))
            .await?;
        Ok(out
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect())
    }

    pub async fn action(&self, id: &str, unit: Option<&str>, action: &str) -> Result<String> {
        let s = self.get(id)?;
        let cmd = match (action, unit) {
            ("daemon-reload", _) => "systemctl daemon-reload".to_string(),
            (_, None) => return Err(Error::msg("Choose a service first")),
            (_, Some(unit)) => {
                check_unit(unit)?;
                let verb = match action {
                    "start" | "stop" | "restart" | "reload" | "try-restart" | "enable"
                    | "disable" | "mask" | "unmask" | "reset-failed" => action.to_string(),
                    "enable-now" => "enable --now".into(),
                    "disable-now" => "disable --now".into(),
                    _ => return Err(Error::msg(format!("Unknown action “{action}”"))),
                };
                format!("systemctl {verb} '{unit}'")
            }
        };
        s.admin_ok(&format!("{cmd} 2>&1"), b"").await
    }

    /// The unit file and the path edits are saved to.
    pub async fn read_unit(&self, id: &str, unit: &str) -> Result<UnitFile> {
        check_unit(unit)?;
        let s = self.get(id)?;
        let (_, path) = s
            .run(&format!(
                "systemctl show '{unit}' --no-pager -p FragmentPath --value"
            ))
            .await?;
        let path = path.trim().to_string();
        let local = format!("/etc/systemd/system/{unit}");
        if path.is_empty() || path.contains('\'') {
            return Ok(UnitFile {
                path: String::new(),
                text: String::new(),
                save_path: local,
                vendor: false,
            });
        }
        let (code, text) = s.run(&format!("cat -- '{path}'")).await?;
        let text = if code == 0 {
            text
        } else {
            s.admin_ok(&format!("cat -- '{path}'"), b"").await?
        };
        Ok(UnitFile {
            vendor: !path.starts_with("/etc/"),
            save_path: local,
            path,
            text: text + "\n",
        })
    }

    /// Write /etc/systemd/system/<unit>, reload systemd, and optionally enable/start it.
    pub async fn write_unit(
        &self,
        id: &str,
        unit: &str,
        text: &str,
        enable: bool,
        start: bool,
    ) -> Result<()> {
        check_unit(unit)?;
        if !unit.ends_with(".service") {
            return Err(Error::msg("Service unit names end in .service"));
        }
        let s = self.get(id)?;
        let path = format!("/etc/systemd/system/{unit}");
        let mut body = text.replace("\r\n", "\n");
        if !body.ends_with('\n') {
            body.push('\n');
        }
        s.admin_ok(&format!("tee '{path}' > /dev/null"), body.as_bytes())
            .await?;
        s.admin_ok("systemctl daemon-reload 2>&1", b"").await?;
        if enable {
            s.admin_ok(&format!("systemctl enable '{unit}' 2>&1"), b"")
                .await?;
        }
        if start {
            s.admin_ok(&format!("systemctl restart '{unit}' 2>&1"), b"")
                .await?;
        }
        Ok(())
    }

    /// Stop, disable and remove a service defined in /etc/systemd/system.
    pub async fn delete_unit(&self, id: &str, unit: &str) -> Result<()> {
        check_unit(unit)?;
        let file = self.read_unit(id, unit).await?;
        if !file.path.starts_with("/etc/systemd/system/") {
            return Err(Error::msg(
                "Only services defined in /etc/systemd/system can be deleted here. Packaged services are removed with the package manager — or mask it instead.",
            ));
        }
        let s = self.get(id)?;
        s.admin_ok(
            &format!(
                "sh -c \"systemctl disable --now '{unit}' 2>&1; rm -f -- '{path}' && rm -rf -- '{path}.d' && systemctl daemon-reload && systemctl reset-failed '{unit}' 2>/dev/null; true\"",
                path = file.path
            ),
            b"",
        )
        .await?;
        Ok(())
    }

    fn journal_args(unit: &str, since: &str) -> Result<String> {
        check_unit(unit)?;
        let since = match since {
            "15m" => "--since '15 min ago'",
            "1h" => "--since '1 hour ago'",
            "today" => "--since today",
            "boot" => "-b",
            "all" | "" => "",
            _ => return Err(Error::msg("Unknown time range")),
        };
        Ok(format!(
            "-u '{unit}' {since} -o short-iso --no-pager --no-hostname"
        ))
    }

    pub async fn logs(&self, id: &str, unit: &str, lines: u32, since: &str) -> Result<String> {
        let s = self.get(id)?;
        let args = Self::journal_args(unit, since)?;
        let cmd = format!("journalctl {args} -n {} 2>&1", lines.clamp(10, 20000));
        let (_, out) = if s.journal_needs_sudo().await? {
            s.admin(&cmd, b"").await?
        } else {
            s.run(&cmd).await?
        };
        Ok(out)
    }

    /// Stream new journal lines for a unit until `unfollow`.
    pub async fn follow(&self, id: &str, unit: &str, sink: Channel<String>) -> Result<String> {
        let s = self.get(id)?;
        let args = Self::journal_args(unit, "all")?;
        let base = format!("journalctl {args} -f -n 0");
        let use_sudo = s.journal_needs_sudo().await?;
        let (channel, early) = s.start_channel(&base, use_sudo).await?;
        self.spawn_stream(id, channel, early, sink)
    }

    /// Run any command on the server, as the login user or (sudo) as root.
    /// Used by the Server, Docker and Fleet views.
    pub async fn exec(
        &self,
        id: &str,
        cmd: &str,
        sudo: bool,
        input: &str,
    ) -> Result<(u32, String)> {
        let s = self.get(id)?;
        if sudo {
            // Through a shell, so pipes, && and builtins all run as root.
            s.admin(
                &format!("sh -c {}", crate::files::shell_quote(cmd)),
                input.as_bytes(),
            )
            .await
        } else {
            ssh::exec_for(&s.conn.handle, cmd, Some(input.as_bytes()), LONG).await
        }
    }

    /// Stream a long-running command's output (docker logs -f, …) until `unfollow`.
    pub async fn stream(
        &self,
        id: &str,
        cmd: &str,
        sudo: bool,
        sink: Channel<String>,
    ) -> Result<String> {
        let s = self.get(id)?;
        // Through a shell, so pipes and && run as root too.
        let wrapped = format!("sh -c {}", crate::files::shell_quote(cmd));
        let (channel, early) = s
            .start_channel(if sudo { &wrapped } else { cmd }, sudo)
            .await?;
        self.spawn_stream(id, channel, early, sink)
    }

    fn spawn_stream(
        &self,
        session_id: &str,
        mut channel: russh::Channel<russh::client::Msg>,
        early: Vec<u8>,
        sink: Channel<String>,
    ) -> Result<String> {
        if !early.is_empty() {
            let _ = sink.send(String::from_utf8_lossy(&early).into_owned());
        }
        let follow_id = uuid::Uuid::new_v4().to_string();
        let stop = CancellationToken::new();
        self.follows
            .lock()
            .insert(follow_id.clone(), (session_id.to_string(), stop.clone()));
        let follows = self.follows.clone();
        let me = follow_id.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.cancelled() => {
                        let _ = channel.close().await;
                        break;
                    }
                    msg = channel.wait() => match msg {
                        Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                            let text = String::from_utf8_lossy(&ssh::strip_mark(&data)).into_owned();
                            if sink.send(text).is_err() {
                                let _ = channel.close().await;
                                break;
                            }
                        }
                        Some(ChannelMsg::Close) | None => break,
                        _ => {}
                    }
                }
            }
            follows.lock().remove(&me);
        });
        Ok(follow_id)
    }

    pub fn is_root(&self, id: &str) -> Result<bool> {
        Ok(self.get(id)?.root)
    }

    pub fn unfollow(&self, follow_id: &str) {
        if let Some((_, stop)) = self.follows.lock().remove(follow_id) {
            stop.cancel();
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitFile {
    /// Where the unit is defined now ("" if it has no file).
    pub path: String,
    pub text: String,
    /// Where saving writes: /etc/systemd/system/<unit>.
    pub save_path: String,
    /// Defined by a package (under /usr or /lib); saving makes a local copy that takes precedence.
    pub vendor: bool,
}
