//! Background checks of watched servers: failed services, full disks and
//! servers that stop answering, reported as desktop notifications.

use crate::ssh::{self, Connected};
use crate::store::{self, Profile};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::Notify;

#[derive(Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub profile_id: String,
    pub profile_name: String,
    /// "failed" | "disk" | "unreachable"
    pub kind: String,
    /// What is wrong, e.g. a unit name or "/ 93%".
    pub detail: String,
    /// When it was first seen (seconds since the epoch).
    pub since: u64,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AlertState {
    pub issues: Vec<Issue>,
    /// profile id → last check time (seconds since the epoch)
    pub checked: HashMap<String, u64>,
    pub interval_minutes: u64,
    pub disk_percent: u8,
}

struct Settings {
    interval: Duration,
    disk_percent: u8,
}

pub struct Alerts {
    issues: Mutex<Vec<Issue>>,
    checked: Mutex<HashMap<String, u64>>,
    failures: Mutex<HashMap<String, u32>>,
    settings: Mutex<Settings>,
    wake: Notify,
}

impl Default for Alerts {
    fn default() -> Self {
        Alerts {
            issues: Mutex::new(Vec::new()),
            checked: Mutex::new(HashMap::new()),
            failures: Mutex::new(HashMap::new()),
            settings: Mutex::new(Settings {
                interval: Duration::from_secs(300),
                disk_percent: 90,
            }),
            wake: Notify::new(),
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

const CHECK: &str = "systemctl list-units --type=service --state=failed --no-legend --plain 2>/dev/null | awk '{print \"FAILED \" $1}'; \
df -P -x tmpfs -x devtmpfs -x overlay -x squashfs -x efivarfs 2>/dev/null | awk 'NR>1 {gsub(\"%\",\"\",$5); print \"DISK \" $5 \" \" $6}'";

impl Alerts {
    pub fn state(&self) -> AlertState {
        let s = self.settings.lock();
        AlertState {
            issues: self.issues.lock().clone(),
            checked: self.checked.lock().clone(),
            interval_minutes: s.interval.as_secs() / 60,
            disk_percent: s.disk_percent,
        }
    }

    pub fn configure(&self, interval_minutes: u64, disk_percent: u8) {
        let mut s = self.settings.lock();
        s.interval = Duration::from_secs(interval_minutes.clamp(1, 1440) * 60);
        s.disk_percent = disk_percent.clamp(50, 100);
    }

    pub fn check_now(&self) {
        self.wake.notify_one();
    }

    /// Forget a server's issues (it was deleted or is no longer watched).
    pub fn forget(&self, app: &AppHandle, profile_id: &str) {
        self.issues.lock().retain(|i| i.profile_id != profile_id);
        self.checked.lock().remove(profile_id);
        let _ = app.emit("alerts", self.state());
    }

    pub fn start(self: &Arc<Self>, app: &AppHandle) {
        let alerts = self.clone();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let mut conns: HashMap<String, Connected> = HashMap::new();
            // Give the app a moment to start before the first round.
            tokio::time::sleep(Duration::from_secs(20)).await;
            loop {
                alerts.round(&app, &mut conns).await;
                let wait = alerts.settings.lock().interval;
                let _ = tokio::time::timeout(wait, alerts.wake.notified()).await;
            }
        });
    }

    async fn round(&self, app: &AppHandle, conns: &mut HashMap<String, Connected>) {
        let watched: Vec<Profile> = store::list()
            .map(|l| l.into_iter().filter(|p| p.watch).collect())
            .unwrap_or_default();
        conns.retain(|id, _| watched.iter().any(|p| &p.id == id));
        let threshold = self.settings.lock().disk_percent;

        for profile in &watched {
            let found = self.check(app, profile, conns, threshold).await;
            let name = profile.label();
            let mut current = self.issues.lock();
            let before: Vec<Issue> = current
                .iter()
                .filter(|i| i.profile_id == profile.id)
                .cloned()
                .collect();
            let Some(found) = found else {
                // Checking failed but not (yet) for long enough to call it down.
                continue;
            };
            let fresh: Vec<Issue> = found
                .into_iter()
                .map(|(kind, detail)| {
                    let since = before
                        .iter()
                        .find(|b| b.kind == kind && b.detail == detail)
                        .map(|b| b.since)
                        .unwrap_or_else(now);
                    Issue {
                        profile_id: profile.id.clone(),
                        profile_name: name.clone(),
                        kind,
                        detail,
                        since,
                    }
                })
                .collect();
            let new_ones: Vec<Issue> = fresh
                .iter()
                .filter(|f| {
                    !before
                        .iter()
                        .any(|b| b.kind == f.kind && b.detail == f.detail)
                })
                .cloned()
                .collect();
            current.retain(|i| i.profile_id != profile.id);
            current.extend(fresh);
            drop(current);
            self.checked.lock().insert(profile.id.clone(), now());
            for issue in new_ones {
                notify(app, &issue);
            }
        }
        // Drop issues of servers that are no longer watched.
        self.issues
            .lock()
            .retain(|i| watched.iter().any(|p| p.id == i.profile_id));
        let _ = app.emit("alerts", self.state());
    }

    /// The problems found on one server, or None when it couldn't be checked
    /// this time but hasn't failed often enough to report it as unreachable.
    async fn check(
        &self,
        app: &AppHandle,
        profile: &Profile,
        conns: &mut HashMap<String, Connected>,
        threshold: u8,
    ) -> Option<Vec<(String, String)>> {
        if conns.get(&profile.id).is_some_and(|c| c.is_closed()) {
            conns.remove(&profile.id);
        }
        if !conns.contains_key(&profile.id) {
            match tokio::time::timeout(Duration::from_secs(30), ssh::connect_quiet(app, profile))
                .await
            {
                Ok(Ok(c)) => {
                    conns.insert(profile.id.clone(), c);
                }
                Ok(Err(e)) => return self.failed(profile, e.to_string()),
                Err(_) => return self.failed(profile, "timed out".into()),
            }
        }
        let handle = &conns[&profile.id].handle;
        let out = match ssh::exec(handle, CHECK, None).await {
            Ok((_, out)) => out,
            Err(e) => {
                conns.remove(&profile.id);
                return self.failed(profile, e.to_string());
            }
        };
        self.failures.lock().remove(&profile.id);
        let mut issues = Vec::new();
        for line in out.lines() {
            if let Some(unit) = line.strip_prefix("FAILED ") {
                issues.push(("failed".to_string(), unit.trim().to_string()));
            } else if let Some(rest) = line.strip_prefix("DISK ") {
                let mut parts = rest.splitn(2, ' ');
                if let (Some(pct), Some(mount)) = (
                    parts.next().and_then(|p| p.parse::<u8>().ok()),
                    parts.next(),
                ) {
                    if pct >= threshold {
                        // The percentage is left out of the identity so a disk
                        // creeping from 91% to 92% isn't a "new" problem.
                        issues.push(("disk".to_string(), mount.to_string()));
                    }
                }
            }
        }
        Some(issues)
    }

    fn failed(&self, profile: &Profile, reason: String) -> Option<Vec<(String, String)>> {
        let mut failures = self.failures.lock();
        let n = failures.entry(profile.id.clone()).or_insert(0);
        *n += 1;
        // One miss can be a blip; report the server after two in a row.
        if *n >= 2 {
            Some(vec![("unreachable".to_string(), reason)])
        } else {
            None
        }
    }
}

fn notify(app: &AppHandle, issue: &Issue) {
    let (title, body) = match issue.kind.as_str() {
        "failed" => (
            format!("{}: service failed", issue.profile_name),
            format!("{} is in a failed state.", issue.detail),
        ),
        "disk" => (
            format!("{}: disk almost full", issue.profile_name),
            format!("The disk mounted at {} is nearly full.", issue.detail),
        ),
        _ => (
            format!("{} is not answering", issue.profile_name),
            issue.detail.clone(),
        ),
    };
    let _ = app.notification().builder().title(title).body(body).show();
}
