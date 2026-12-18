//! Connecting and authenticating. Terminals, the file browser and transfer
//! workers all go through `connect`.

use crate::error::{Error, Result};
use crate::prompt;
use crate::store::{self, Profile};
use russh::client::{self, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::ChannelMsg;
use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::AppHandle;

pub struct Client {
    app: AppHandle,
    host_id: String,
    /// False for background checks: never stop to ask a person anything.
    interactive: bool,
}

#[derive(Serialize, Deserialize, Clone)]
struct KnownHost {
    alg: String,
    fingerprint: String,
}

fn known_hosts_file() -> PathBuf {
    store::config_dir().join("known_hosts.json")
}

static KNOWN_HOSTS_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// The trusted host keys. A damaged file is an error rather than "no keys",
/// which would quietly drop every pinned key.
fn load_known_hosts() -> Result<HashMap<String, KnownHost>> {
    match std::fs::read(known_hosts_file()) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| {
            Error::msg(format!(
                "The trusted host key file is damaged — fix or remove {}",
                known_hosts_file().display()
            ))
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(e) => Err(e.into()),
    }
}

fn remember_host(host_id: &str, entry: KnownHost) -> Result<()> {
    let _guard = KNOWN_HOSTS_LOCK.lock();
    let mut all = load_known_hosts()?;
    all.insert(host_id.to_string(), entry);
    let tmp = known_hosts_file().with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&all)?)?;
    std::fs::rename(tmp, known_hosts_file())?;
    Ok(())
}

impl client::Handler for Client {
    type Error = Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool> {
        let key = key.public_key();
        let seen = KnownHost {
            alg: key.algorithm().to_string(),
            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        };
        let known = load_known_hosts()?.get(&self.host_id).cloned();

        let (kind, title, message) = match &known {
            Some(k) if k.fingerprint == seen.fingerprint => return Ok(true),
            Some(_) => (
                "hostkey-changed",
                "The host key has changed",
                format!(
                    "{} is presenting a different key than the one saved earlier. \
                     The server may have been reinstalled, or someone may be intercepting the connection.",
                    self.host_id
                ),
            ),
            None => (
                "hostkey",
                "Trust this server?",
                format!("This is the first connection to {}. Check that the fingerprint matches the server.", self.host_id),
            ),
        };
        let detail = format!("{} {}", seen.alg, seen.fingerprint);
        if !self.interactive {
            return Err(Error::msg(if known.is_some() {
                "The host key has changed"
            } else {
                "The host key hasn't been trusted yet — connect once by hand first"
            }));
        }
        match prompt::ask(&self.app, kind, title, &message, &detail).await {
            Some(_) => {
                remember_host(&self.host_id, seen)?;
                Ok(true)
            }
            None => Err(Error::msg("Host key was not accepted")),
        }
    }
}

pub struct Connected {
    pub handle: Handle<Client>,
    /// The login password, when password auth was used. Reused for sudo.
    pub password: Option<String>,
    /// The jump host this connection runs through; dropping it closes both.
    pub jump: Option<Box<Connected>>,
}

impl Connected {
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed() || self.jump.as_ref().is_some_and(|j| j.is_closed())
    }
}

type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

const MAX_HOPS: usize = 4;

fn expand_home(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(path)
}

pub async fn connect(
    app: &AppHandle,
    profile: &Profile,
    status: &(dyn Fn(&str) + Send + Sync),
) -> Result<Connected> {
    connect_hop(app.clone(), profile.clone(), status, 0, true).await
}

/// Connect without asking anything: an unknown host key, a missing password
/// or a locked key is an error instead of a question. For background checks.
pub async fn connect_quiet(app: &AppHandle, profile: &Profile) -> Result<Connected> {
    connect_hop(app.clone(), profile.clone(), &|_| {}, 0, false).await
}

/// Connect to `profile`, first connecting to its jump host (and that one's)
/// when it has one. Boxed because it recurses.
fn connect_hop<'a>(
    app: AppHandle,
    profile: Profile,
    status: &'a (dyn Fn(&str) + Send + Sync),
    depth: usize,
    interactive: bool,
) -> BoxFuture<'a, Result<Connected>> {
    Box::pin(async move {
        if depth > MAX_HOPS {
            return Err(Error::msg(
                "Too many jump hosts — check that they don't point at each other",
            ));
        }
        let jump = if profile.jump_id.is_empty() {
            None
        } else {
            let via = store::get(&profile.jump_id).map_err(|_| {
                Error::msg(format!(
                    "The jump host for {} no longer exists",
                    profile.label()
                ))
            })?;
            Some(Box::new(
                connect_hop(app.clone(), via, status, depth + 1, interactive).await?,
            ))
        };
        connect_direct(&app, &profile, status, jump, interactive).await
    })
}

async fn connect_direct(
    app: &AppHandle,
    profile: &Profile,
    status: &(dyn Fn(&str) + Send + Sync),
    jump: Option<Box<Connected>>,
    interactive: bool,
) -> Result<Connected> {
    let config = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 4,
        nodelay: true,
        ..Default::default()
    });
    let host_id = if profile.port == 22 {
        profile.host.clone()
    } else {
        format!("{}:{}", profile.host, profile.port)
    };
    let handler = Client {
        app: app.clone(),
        host_id: host_id.clone(),
        interactive,
    };

    // The handshake includes the host key question, so only the dial gets a
    // short deadline; a person may take a while to compare fingerprints.
    let mut handle = match &jump {
        Some(via) => {
            status(&format!("Connecting to {host_id} through the jump host…"));
            let channel = tokio::time::timeout(
                Duration::from_secs(15),
                via.handle.channel_open_direct_tcpip(
                    profile.host.clone(),
                    profile.port as u32,
                    "127.0.0.1",
                    0,
                ),
            )
            .await
            .map_err(|_| Error::msg(format!("Timed out reaching {host_id} from the jump host")))?
            .map_err(|e| Error::msg(format!("The jump host could not reach {host_id}: {e}")))?;
            client::connect_stream(config, channel.into_stream(), handler).await?
        }
        None => {
            status(&format!("Connecting to {host_id}…"));
            let addr = (profile.host.as_str(), profile.port);
            let stream = tokio::time::timeout(
                Duration::from_secs(15),
                tokio::net::TcpStream::connect(addr),
            )
            .await
            .map_err(|_| Error::msg(format!("Timed out connecting to {host_id}")))?
            .map_err(|e| Error::msg(format!("Could not reach {host_id}: {e}")))?;
            let _ = stream.set_nodelay(true);
            client::connect_stream(config, stream, handler).await?
        }
    };

    status(&format!("Authenticating as {}…", profile.username));
    let user = profile.username.clone();
    let used_password;

    if profile.auth == "key" {
        if profile.key_path.is_empty() {
            return Err(Error::msg("No private key file is set for this connection"));
        }
        let path = expand_home(&profile.key_path);
        let mut passphrase = store::secret(&profile.id, "passphrase");
        let key = loop {
            match russh::keys::load_secret_key(&path, passphrase.as_deref()) {
                Ok(k) => break k,
                Err(russh::keys::Error::IO(e)) => {
                    return Err(Error::msg(format!(
                        "Could not read {}: {e}",
                        path.display()
                    )))
                }
                Err(e) if !interactive => {
                    return Err(Error::msg(format!("Could not unlock the private key: {e}")))
                }
                Err(e) => {
                    let asked = prompt::ask(
                        app,
                        "passphrase",
                        "Key passphrase",
                        &format!("Enter the passphrase for {}", path.display()),
                        &if passphrase.is_some() {
                            e.to_string()
                        } else {
                            String::new()
                        },
                    )
                    .await;
                    match asked {
                        Some(p) => passphrase = Some(p),
                        None => {
                            return Err(Error::msg(format!(
                                "Could not unlock the private key: {e}"
                            )))
                        }
                    }
                }
            }
        };
        let hash = handle.best_supported_rsa_hash().await?.flatten();
        let res = handle
            .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
            .await?;
        if !res.success() {
            return Err(Error::msg("The server rejected this key"));
        }
        // A password saved alongside a key is still useful for sudo.
        used_password = store::secret(&profile.id, "password");
    } else {
        let password = match store::secret(&profile.id, "password") {
            Some(p) => p,
            None if !interactive => return Err(Error::msg("No saved password")),
            None => prompt::ask(
                app,
                "password",
                "Password required",
                &format!(
                    "Enter the password for {}@{}",
                    profile.username, profile.host
                ),
                "",
            )
            .await
            .ok_or_else(|| Error::msg("No password was provided"))?,
        };
        let mut ok = handle
            .authenticate_password(user.clone(), password.clone())
            .await?
            .success();
        if !ok {
            // Many servers only take passwords through keyboard-interactive.
            // A server that has already given up drops the connection here;
            // that is still a failed login, not a transport error to report.
            if let Ok(mut step) = handle
                .authenticate_keyboard_interactive_start(user, None)
                .await
            {
                for _ in 0..4 {
                    match step {
                        KeyboardInteractiveAuthResponse::Success => {
                            ok = true;
                            break;
                        }
                        KeyboardInteractiveAuthResponse::Failure { .. } => break,
                        KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                            let answers = prompts.iter().map(|_| password.clone()).collect();
                            match handle
                                .authenticate_keyboard_interactive_respond(answers)
                                .await
                            {
                                Ok(next) => step = next,
                                Err(_) => break,
                            }
                        }
                    }
                }
            }
        }
        if !ok {
            return Err(Error::msg(
                "Authentication failed. Check the username and password.",
            ));
        }
        used_password = Some(password);
    }

    Ok(Connected {
        handle,
        password: used_password,
        jump,
    })
}

/// Run a command without a terminal and wait for it. Returns the exit code
/// and whatever it printed.
pub async fn exec(
    handle: &Handle<Client>,
    command: &str,
    stdin: Option<&[u8]>,
) -> Result<(u32, String)> {
    exec_for(handle, command, stdin, Duration::from_secs(20)).await
}

/// `exec` with a chosen time limit, for commands that may take a while
/// (restarting a slow service, for one).
pub async fn exec_for(
    handle: &Handle<Client>,
    command: &str,
    stdin: Option<&[u8]>,
    limit: Duration,
) -> Result<(u32, String)> {
    let mut channel = handle.channel_open_session().await?;
    channel.exec(true, command).await?;
    if let Some(input) = stdin {
        channel.data(input).await?;
    }
    channel.eof().await?;

    let mut code = 255;
    let mut out = Vec::new();
    let wait = async {
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => out.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, .. } => out.extend_from_slice(&data),
                ChannelMsg::ExitStatus { exit_status } => code = exit_status,
                _ => {}
            }
        }
    };
    tokio::time::timeout(limit, wait)
        .await
        .map_err(|_| Error::msg("The server did not answer in time"))?;
    Ok((code, String::from_utf8_lossy(&out).trim().to_string()))
}

/// The prompt Terrust asks sudo to print, so it can tell when sudo really
/// wants the password.
pub const SUDO_MARK: &str = "[terrust:sudo-password]";

/// Run `sudo -S -k -p MARK <rest>` on a new channel and type `password` only
/// when sudo asks for it. Because the password is never sent blind, it can't
/// end up in the command's own input (cached credentials, NOPASSWD rules).
/// Returns the channel, any output seen so far, and the exit code if it ended.
pub async fn sudo_channel(
    handle: &Handle<Client>,
    rest: &str,
    password: &str,
) -> Result<(russh::Channel<client::Msg>, Vec<u8>, Option<u32>)> {
    let mut channel = handle.channel_open_session().await?;
    // -k: ignore cached credentials, so a password-protected sudo always asks.
    channel
        .exec(true, format!("sudo -S -k -p '{SUDO_MARK}' {rest}"))
        .await?;
    let mut early = Vec::new();
    let mut exit = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let Ok(msg) = tokio::time::timeout_at(deadline, channel.wait()).await else {
            break;
        };
        match msg {
            Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                early.extend_from_slice(&data);
                if contains(&early, SUDO_MARK.as_bytes()) {
                    channel.data(format!("{password}\n").as_bytes()).await?;
                    early = strip_mark(&early);
                }
                // Either sudo asked and got its answer, or the command is
                // already talking: in both cases stop watching for the prompt.
                break;
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => exit = Some(exit_status),
            Some(ChannelMsg::Close) | None => break,
            _ => {}
        }
    }
    Ok((channel, early, exit))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Remove sudo's prompt (it can repeat after a wrong password) from output.
pub fn strip_mark(bytes: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(bytes)
        .replace(SUDO_MARK, "")
        .into_bytes()
}

/// Run a command through sudo with a password, then send `input` and wait.
pub async fn exec_sudo(
    handle: &Handle<Client>,
    rest: &str,
    password: &str,
    input: &[u8],
    limit: Duration,
) -> Result<(u32, String)> {
    let (mut channel, mut out, exit) = sudo_channel(handle, rest, password).await?;
    let mut code = exit.unwrap_or(255);
    if exit.is_none() {
        if !input.is_empty() {
            channel.data(input).await?;
        }
        channel.eof().await?;
        let wait = async {
            while let Some(msg) = channel.wait().await {
                match msg {
                    ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                        out.extend_from_slice(&data)
                    }
                    ChannelMsg::ExitStatus { exit_status } => code = exit_status,
                    _ => {}
                }
            }
        };
        tokio::time::timeout(limit, wait)
            .await
            .map_err(|_| Error::msg("The server did not answer in time"))?;
    }
    Ok((
        code,
        String::from_utf8_lossy(&strip_mark(&out))
            .trim()
            .to_string(),
    ))
}

/// Work out how to run commands as `user` through sudo: `None` when sudo
/// needs no password, or the password that works (the login one if it does,
/// else asked for).
pub async fn sudo_password(
    app: &AppHandle,
    conn: &Connected,
    login: &str,
    user: &str,
    purpose: &str,
) -> Result<Option<String>> {
    let (code, _) = exec(&conn.handle, &format!("sudo -n -u {user} true"), None).await?;
    if code == 0 {
        return Ok(None);
    }
    let mut candidate = conn.password.clone();
    for _ in 0..3 {
        let pw = match candidate.take() {
            Some(p) => p,
            None => prompt::ask(
                app,
                "password",
                "sudo password",
                &format!("Enter the password for {login} to {purpose} as {user}"),
                "",
            )
            .await
            .ok_or_else(|| Error::msg("sudo needs a password"))?,
        };
        let input = format!("{pw}\n");
        let (code, out) = exec(
            &conn.handle,
            &format!("sudo -S -k -p '' -u {user} true"),
            Some(input.as_bytes()),
        )
        .await?;
        if code == 0 {
            return Ok(Some(pw));
        }
        if out.contains("not in the sudoers") || out.contains("not allowed") {
            return Err(Error::msg(format!(
                "{login} is not allowed to use sudo on this server"
            )));
        }
        // Not a password problem: asking again won't help.
        if code == 127
            || out.contains("command not found")
            || out.contains("terminal is required")
            || out.contains("no tty present")
        {
            return Err(Error::msg(format!("sudo can't be used here: {out}")));
        }
    }
    Err(Error::msg("sudo didn't accept the password"))
}

const SFTP_SERVER_SEARCH: &str =
    "for p in /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server \
/usr/lib/ssh/sftp-server /usr/libexec/sftp-server /usr/lib/sftp-server /usr/lib64/ssh/sftp-server; \
do [ -x \"$p\" ] && exec \"$p\"; done; exit 127";

/// Open an SFTP session. With `sudo` on the profile, the SFTP server is
/// started through sudo so files are read and written as that user.
pub async fn open_sftp(
    app: &AppHandle,
    conn: &Connected,
    profile: &Profile,
) -> Result<SftpSession> {
    let channel = conn.handle.channel_open_session().await?;

    if !profile.sudo {
        channel.request_subsystem(true, "sftp").await?;
        return Ok(SftpSession::new(channel.into_stream()).await?);
    }

    let user = profile.sudo_user();
    if !store::valid_unix_name(user) {
        return Err(Error::msg("The sudo user name contains invalid characters"));
    }

    // Feeding a password to a sudo that didn't ask would corrupt the SFTP stream.
    let password = sudo_password(app, conn, &profile.username, user, "browse files").await?;

    let server = format!("-u {user} sh -c '{SFTP_SERVER_SEARCH}'");
    let channel = match password {
        None => {
            channel.exec(true, format!("sudo -n {server}")).await?;
            channel
        }
        Some(pw) => {
            drop(channel);
            let (ch, early, exit) = sudo_channel(&conn.handle, &server, &pw).await?;
            // The SFTP server says nothing before the client speaks, so any
            // output here is an error from sudo.
            if exit.is_some() || !early.is_empty() {
                return Err(Error::msg(format!(
                    "Could not start the SFTP server through sudo: {}",
                    String::from_utf8_lossy(&early).trim()
                )));
            }
            ch
        }
    };
    SftpSession::new(channel.into_stream()).await.map_err(|e| {
        Error::msg(format!(
            "Could not start the SFTP server through sudo ({e}). \
             The server may not have an sftp-server binary, or sudo may require a terminal."
        ))
    })
}
