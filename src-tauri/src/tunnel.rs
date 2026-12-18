//! Local port forwards ("tunnels"). Each running forward listens on
//! 127.0.0.1:<local port> and carries every connection to the target through
//! its own SSH connection, which is re-established if it drops.

use crate::error::{Error, Result};
use crate::ssh::{self, Connected};
use crate::store::{self, Forward};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelInfo {
    pub profile_id: String,
    pub forward_id: String,
    pub local_port: u16,
    pub target: String,
    /// "starting" | "active" | "error"
    pub status: String,
    pub error: Option<String>,
    pub connections: u32,
}

struct Running {
    info: TunnelInfo,
    stop: CancellationToken,
}

#[derive(Default)]
pub struct Tunnels {
    running: Mutex<HashMap<String, Running>>,
}

fn key(profile_id: &str, forward_id: &str) -> String {
    format!("{profile_id}/{forward_id}")
}

impl Tunnels {
    pub fn list(&self) -> Vec<TunnelInfo> {
        self.running
            .lock()
            .values()
            .map(|r| r.info.clone())
            .collect()
    }

    fn publish(&self, app: &AppHandle) {
        let _ = app.emit("tunnels", self.list());
    }

    fn set(&self, app: &AppHandle, k: &str, f: impl FnOnce(&mut TunnelInfo)) {
        if let Some(r) = self.running.lock().get_mut(k) {
            f(&mut r.info);
        }
        self.publish(app);
    }

    pub fn stop(&self, app: &AppHandle, profile_id: &str, forward_id: &str) {
        if let Some(r) = self.running.lock().remove(&key(profile_id, forward_id)) {
            r.stop.cancel();
        }
        self.publish(app);
    }

    /// Start every forward marked "auto" for this connection.
    pub async fn start_auto(self: &Arc<Self>, app: &AppHandle, profile_id: &str) {
        let Ok(profile) = store::get(profile_id) else {
            return;
        };
        for f in profile.forwards.iter().filter(|f| f.auto) {
            let _ = self.start(app, profile_id, &f.id).await;
        }
    }

    pub async fn start(
        self: &Arc<Self>,
        app: &AppHandle,
        profile_id: &str,
        forward_id: &str,
    ) -> Result<()> {
        let profile = store::get(profile_id)?;
        let forward: Forward = profile
            .forwards
            .iter()
            .find(|f| f.id == forward_id)
            .cloned()
            .ok_or_else(|| Error::msg("This port forward no longer exists"))?;
        let k = key(profile_id, forward_id);
        let stop = CancellationToken::new();
        {
            // Check and claim in one step, so two callers can't both start it.
            let mut running = self.running.lock();
            if running.get(&k).is_some_and(|r| r.info.status != "error") {
                return Ok(());
            }
            if let Some(old) = running.remove(&k) {
                old.stop.cancel();
            }
            running.insert(
                k.clone(),
                Running {
                    info: TunnelInfo {
                        profile_id: profile_id.to_string(),
                        forward_id: forward_id.to_string(),
                        local_port: forward.local_port,
                        target: format!("{}:{}", forward.remote_host, forward.remote_port),
                        status: "starting".into(),
                        error: None,
                        connections: 0,
                    },
                    stop: stop.clone(),
                },
            );
        }
        self.publish(app);

        // A previous listener on the port may take a moment to be released.
        let mut bound = None;
        let mut last_error = String::new();
        for _ in 0..10 {
            match TcpListener::bind(("127.0.0.1", forward.local_port)).await {
                Ok(l) => {
                    bound = Some(l);
                    break;
                }
                Err(e) => {
                    last_error = e.to_string();
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
            }
        }
        let Some(listener) = bound else {
            self.running.lock().remove(&k);
            self.publish(app);
            return Err(Error::msg(format!(
                "Port {} on this computer is not available: {last_error}",
                forward.local_port
            )));
        };

        let tunnels = self.clone();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let mut conn: Option<Connected> = None;
            // Connect straight away so problems (and the host key question) show up now.
            ensure(&app, &tunnels, &k, &profile, &mut conn).await;
            loop {
                let accepted = tokio::select! {
                    _ = stop.cancelled() => break,
                    a = listener.accept() => a,
                };
                let Ok((tcp, peer)) = accepted else { continue };
                if !ensure(&app, &tunnels, &k, &profile, &mut conn).await {
                    continue;
                }
                let handle = &conn.as_ref().unwrap().handle;
                let channel = match handle
                    .channel_open_direct_tcpip(
                        forward.remote_host.clone(),
                        forward.remote_port as u32,
                        "127.0.0.1",
                        peer.port() as u32,
                    )
                    .await
                {
                    Ok(c) => c,
                    Err(e) => {
                        tunnels.set(&app, &k, |i| {
                            i.error = Some(format!("The server could not reach the target: {e}"))
                        });
                        continue;
                    }
                };
                tunnels.set(&app, &k, |i| {
                    i.connections += 1;
                    i.error = None;
                });
                let (tunnels2, app2, k2, stop2) =
                    (tunnels.clone(), app.clone(), k.clone(), stop.clone());
                tauri::async_runtime::spawn(async move {
                    let mut tcp = tcp;
                    let mut stream = channel.into_stream();
                    tokio::select! {
                        _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream) => {}
                        _ = stop2.cancelled() => {}
                    }
                    tunnels2.set(&app2, &k2, |i| {
                        i.connections = i.connections.saturating_sub(1)
                    });
                });
            }
        });
        Ok(())
    }
}

/// Make sure there is a live SSH connection; reports the outcome as the tunnel status.
async fn ensure(
    app: &AppHandle,
    tunnels: &Tunnels,
    k: &str,
    profile: &store::Profile,
    conn: &mut Option<Connected>,
) -> bool {
    if conn.as_ref().is_some_and(|c| !c.is_closed()) {
        return true;
    }
    tunnels.set(app, k, |i| i.status = "starting".into());
    match ssh::connect(app, profile, &|_| {}).await {
        Ok(c) => {
            *conn = Some(c);
            tunnels.set(app, k, |i| {
                i.status = "active".into();
                i.error = None;
            });
            true
        }
        Err(e) => {
            *conn = None;
            tunnels.set(app, k, |i| {
                i.status = "error".into();
                i.error = Some(e.to_string());
            });
            false
        }
    }
}
