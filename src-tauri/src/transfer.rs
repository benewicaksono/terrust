//! The transfer queue. Jobs run on a small pool of background workers that
//! own their SSH connections, so transfers carry on while terminals and the
//! file browser are in use, and after the window is closed to the tray.

use crate::error::{Error, Result};
use crate::files::join_remote;
use crate::ssh;
use crate::store;
use parking_lot::Mutex;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::OpenFlags;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

pub const WORKERS: usize = 3;
const CHUNK: usize = 256 * 1024;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    /// "upload" | "download"
    pub direction: String,
    pub local: String,
    pub remote: String,
    pub name: String,
    pub is_dir: bool,
    /// "queued" | "scanning" | "running" | "paused" | "done" | "error" | "canceled"
    pub status: String,
    pub total: u64,
    pub done: u64,
    pub files_total: u32,
    pub files_done: u32,
    /// Bytes per second, smoothed.
    pub speed: f64,
    pub error: Option<String>,
    /// Continue from what was already copied instead of starting over.
    pub resumable: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewJob {
    pub profile_id: String,
    pub direction: String,
    /// Full path of the local file or folder (source for uploads, destination for downloads).
    pub local: String,
    /// Full path on the server (destination for uploads, source for downloads).
    pub remote: String,
    pub is_dir: bool,
}

struct Slot {
    job: Job,
    cancel: CancellationToken,
    /// Set before `cancel` fires when the job is being paused, not canceled.
    pausing: bool,
    /// The file that was being written when the job stopped, kept for resuming.
    partial: Option<String>,
}

#[derive(Default)]
pub struct Transfers {
    slots: Mutex<Vec<Slot>>,
    wake: Notify,
}

fn is_active(status: &str) -> bool {
    matches!(status, "queued" | "scanning" | "running")
}

impl Transfers {
    pub fn list(&self) -> Vec<Job> {
        self.slots.lock().iter().map(|s| s.job.clone()).collect()
    }

    pub fn active(&self) -> usize {
        self.slots
            .lock()
            .iter()
            .filter(|s| is_active(&s.job.status))
            .count()
    }

    fn publish(&self, app: &AppHandle) {
        let _ = app.emit("transfers", self.list());
    }

    pub fn enqueue(&self, app: &AppHandle, items: Vec<NewJob>) -> Result<()> {
        let mut names: HashMap<String, String> = HashMap::new();
        let mut slots = self.slots.lock();
        for item in items {
            let profile_name = match names.get(&item.profile_id) {
                Some(n) => n.clone(),
                None => {
                    let n = store::get(&item.profile_id)?.label();
                    names.insert(item.profile_id.clone(), n.clone());
                    n
                }
            };
            let source = if item.direction == "upload" {
                &item.local
            } else {
                &item.remote
            };
            let name = source
                .trim_end_matches(['/', '\\'])
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(source)
                .to_string();
            slots.push(Slot {
                job: Job {
                    id: uuid::Uuid::new_v4().to_string(),
                    profile_id: item.profile_id,
                    profile_name,
                    direction: item.direction,
                    local: item.local,
                    remote: item.remote,
                    name,
                    is_dir: item.is_dir,
                    status: "queued".into(),
                    total: 0,
                    done: 0,
                    files_total: 0,
                    files_done: 0,
                    speed: 0.0,
                    error: None,
                    resumable: false,
                },
                cancel: CancellationToken::new(),
                pausing: false,
                partial: None,
            });
        }
        drop(slots);
        self.publish(app);
        self.wake.notify_one();
        Ok(())
    }

    pub fn pause(&self, app: &AppHandle, id: &str) {
        let mut slots = self.slots.lock();
        if let Some(slot) = slots.iter_mut().find(|s| s.job.id == id) {
            if slot.job.status == "queued" {
                slot.job.status = "paused".into();
            } else if is_active(&slot.job.status) {
                slot.pausing = true;
                slot.cancel.cancel();
            }
        }
        drop(slots);
        self.publish(app);
    }

    pub fn resume(&self, app: &AppHandle, id: &str) {
        let mut slots = self.slots.lock();
        if let Some(slot) = slots.iter_mut().find(|s| s.job.id == id) {
            if slot.job.status == "paused" {
                slot.job.status = "queued".into();
                slot.job.speed = 0.0;
                slot.cancel = CancellationToken::new();
                slot.pausing = false;
            }
        }
        drop(slots);
        self.publish(app);
        self.wake.notify_one();
    }

    pub fn cancel(&self, app: &AppHandle, id: &str) {
        let mut slots = self.slots.lock();
        if let Some(slot) = slots.iter_mut().find(|s| s.job.id == id) {
            if slot.job.status == "queued"
                || slot.job.status == "paused"
                || slot.job.status == "error"
            {
                slot.job.status = "canceled".into();
                slot.job.resumable = false;
                if let Some(path) = slot.partial.take() {
                    if slot.job.direction == "download" && path.ends_with(".part") {
                        let _ = std::fs::remove_file(path);
                    }
                }
            } else if is_active(&slot.job.status) {
                // The worker marks it canceled once it has let go of the file.
                slot.cancel.cancel();
            }
        }
        drop(slots);
        self.publish(app);
    }

    pub fn retry(&self, app: &AppHandle, id: &str) {
        let mut slots = self.slots.lock();
        if let Some(slot) = slots.iter_mut().find(|s| s.job.id == id) {
            if matches!(slot.job.status.as_str(), "error" | "canceled") {
                slot.job.status = "queued".into();
                slot.job.error = None;
                slot.job.done = 0;
                slot.job.total = 0;
                slot.job.files_done = 0;
                slot.job.files_total = 0;
                slot.job.speed = 0.0;
                slot.cancel = CancellationToken::new();
                slot.pausing = false;
            }
        }
        drop(slots);
        self.publish(app);
        self.wake.notify_one();
    }

    pub fn remove(&self, app: &AppHandle, id: &str) {
        self.slots
            .lock()
            .retain(|s| s.job.id != id || is_active(&s.job.status));
        self.publish(app);
    }

    pub fn clear_finished(&self, app: &AppHandle) {
        self.slots.lock().retain(|s| is_active(&s.job.status));
        self.publish(app);
    }

    fn take_next(&self) -> Option<(Job, CancellationToken, Option<String>)> {
        let mut slots = self.slots.lock();
        let slot = slots.iter_mut().find(|s| s.job.status == "queued")?;
        slot.job.status = "scanning".into();
        let taken = (slot.job.clone(), slot.cancel.clone(), slot.partial.take());
        if slots.iter().any(|s| s.job.status == "queued") {
            // One permit only wakes one worker; pass it on while work remains.
            self.wake.notify_one();
        }
        Some(taken)
    }

    /// Record how a job stopped. Returns true when it was paused.
    fn stopped(&self, id: &str, partial: Option<String>, keep: bool) -> bool {
        let mut slots = self.slots.lock();
        let Some(slot) = slots.iter_mut().find(|s| s.job.id == id) else {
            return false;
        };
        let paused = std::mem::take(&mut slot.pausing);
        if keep || paused {
            slot.partial = partial;
            slot.job.resumable = true;
        } else {
            slot.partial = None;
            slot.job.resumable = false;
        }
        paused
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut Job)) -> Option<Job> {
        let mut slots = self.slots.lock();
        let slot = slots.iter_mut().find(|s| s.job.id == id)?;
        f(&mut slot.job);
        Some(slot.job.clone())
    }
}

struct Conn {
    sftp: SftpSession,
    _conn: ssh::Connected,
}

pub fn spawn_workers(app: &AppHandle, transfers: Arc<Transfers>) {
    for _ in 0..WORKERS {
        let app = app.clone();
        let transfers = transfers.clone();
        tauri::async_runtime::spawn(async move {
            // Connections are kept between jobs so a queue of small files
            // doesn't pay for a new SSH handshake each time.
            let mut conns: HashMap<String, Conn> = HashMap::new();
            loop {
                let Some((job, cancel, resume_from)) = transfers.take_next() else {
                    if tokio::time::timeout(Duration::from_secs(60), transfers.wake.notified())
                        .await
                        .is_err()
                    {
                        conns.clear();
                    }
                    continue;
                };
                transfers.publish(&app);

                let partial: Mutex<Option<String>> = Mutex::new(None);
                let created = Mutex::new(false);
                let outcome = tokio::select! {
                    r = run_job(&app, &transfers, &mut conns, &job, resume_from.as_deref(), &partial, &created) => r,
                    _ = cancel.cancelled() => Err(Error::Canceled),
                };

                let leftover = partial.lock().take();
                let canceled = matches!(outcome, Err(Error::Canceled));
                // Failures and pauses keep the half-copied file so the job can
                // continue later; a cancel cleans it up.
                let paused =
                    transfers.stopped(&job.id, leftover.clone(), outcome.is_err() && !canceled);
                // Only remove what this transfer created; a file that was being
                // overwritten is left (already partly replaced) rather than deleted.
                if canceled && !paused && *created.lock() {
                    if let Some(path) = leftover {
                        if job.direction == "download" {
                            let _ = std::fs::remove_file(&path);
                        } else if let Some(conn) = conns.get(&job.profile_id) {
                            let _ = tokio::time::timeout(
                                Duration::from_secs(5),
                                conn.sftp.remove_file(path.as_str()),
                            )
                            .await;
                        }
                    }
                }
                if outcome.is_err() {
                    // The session may have requests in flight; start clean next time.
                    conns.remove(&job.profile_id);
                }

                transfers.update(&job.id, |j| {
                    j.speed = 0.0;
                    match &outcome {
                        Ok(()) => {
                            j.status = "done".into();
                            j.done = j.total;
                            j.resumable = false;
                        }
                        Err(Error::Canceled) if paused => j.status = "paused".into(),
                        Err(Error::Canceled) => j.status = "canceled".into(),
                        Err(e) => {
                            j.status = "error".into();
                            j.error = Some(e.to_string());
                        }
                    }
                });
                transfers.publish(&app);
            }
        });
    }
}

/// Throttled progress reporting with a smoothed speed.
struct Progress<'a> {
    app: &'a AppHandle,
    transfers: &'a Transfers,
    id: &'a str,
    pending: u64,
    last: Instant,
    speed: f64,
}

impl Progress<'_> {
    fn add(&mut self, bytes: u64) {
        self.pending += bytes;
        let elapsed = self.last.elapsed();
        if elapsed >= Duration::from_millis(150) {
            self.flush(elapsed);
        }
    }

    fn flush(&mut self, elapsed: Duration) {
        let instant = self.pending as f64 / elapsed.as_secs_f64().max(0.001);
        self.speed = if self.speed == 0.0 {
            instant
        } else {
            self.speed * 0.7 + instant * 0.3
        };
        let (pending, speed) = (std::mem::take(&mut self.pending), self.speed);
        self.last = Instant::now();
        if let Some(job) = self.transfers.update(self.id, |j| {
            j.done += pending;
            j.speed = speed;
        }) {
            let _ = self.app.emit("transfer:progress", job);
        }
    }

    /// Count bytes that were already copied before this run.
    fn skip(&mut self, bytes: u64) {
        if bytes == 0 {
            return;
        }
        if let Some(job) = self.transfers.update(self.id, |j| j.done += bytes) {
            let _ = self.app.emit("transfer:progress", job);
        }
    }

    fn file_done(&mut self) {
        let elapsed = self.last.elapsed();
        let pending = std::mem::take(&mut self.pending);
        if let Some(job) = self.transfers.update(self.id, |j| {
            j.done += pending;
            j.files_done += 1;
        }) {
            if elapsed >= Duration::from_millis(150) {
                self.last = Instant::now();
                let _ = self.app.emit("transfer:progress", job);
            }
        }
    }
}

/// Create the folders above a remote file that don't exist yet.
async fn ensure_remote_parent(sftp: &SftpSession, path: &str) -> Result<()> {
    let Some((parent, _)) = path.rsplit_once('/') else {
        return Ok(());
    };
    if parent.is_empty() || sftp.try_exists(parent).await.unwrap_or(false) {
        return Ok(());
    }
    let mut acc = String::new();
    for part in parent.split('/') {
        if part.is_empty() {
            acc.push('/');
            continue;
        }
        if !acc.is_empty() && !acc.ends_with('/') {
            acc.push('/');
        }
        acc.push_str(part);
        if !sftp.try_exists(acc.as_str()).await.unwrap_or(false) {
            sftp.create_dir(acc.as_str())
                .await
                .map_err(|e| Error::msg(format!("Could not create {acc}: {e}")))?;
        }
    }
    Ok(())
}

struct FilePlan {
    local: PathBuf,
    remote: String,
    size: u64,
    /// Modification time of the source (seconds), when known.
    mtime: Option<u64>,
}

fn local_mtime(meta: &std::fs::Metadata) -> Option<u64> {
    meta.modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

async fn run_job(
    app: &AppHandle,
    transfers: &Transfers,
    conns: &mut HashMap<String, Conn>,
    job: &Job,
    resume_from: Option<&str>,
    partial: &Mutex<Option<String>>,
    created: &Mutex<bool>,
) -> Result<()> {
    if !conns.contains_key(&job.profile_id) {
        let profile = store::get(&job.profile_id)?;
        let connected = ssh::connect(app, &profile, &|_| {}).await?;
        let sftp = ssh::open_sftp(app, &connected, &profile).await?;
        sftp.set_timeout(60);
        conns.insert(
            job.profile_id.clone(),
            Conn {
                sftp,
                _conn: connected,
            },
        );
    }
    let sftp = &conns[&job.profile_id].sftp;
    let upload = job.direction == "upload";
    let resuming = job.resumable;

    // Work out everything to copy first, so the total is known up front.
    let mut plan = Vec::new();
    if upload {
        scan_local(
            sftp,
            Path::new(&job.local),
            &job.remote,
            job.is_dir,
            &mut plan,
        )
        .await?;
    } else {
        scan_remote(
            sftp,
            &job.remote,
            Path::new(&job.local),
            job.is_dir,
            &mut plan,
        )
        .await?;
    }
    let total: u64 = plan.iter().map(|f| f.size).sum();
    transfers.update(&job.id, |j| {
        j.status = "running".into();
        j.total = total;
        j.done = 0;
        j.files_done = 0;
        j.files_total = plan.len() as u32;
    });
    transfers.publish(app);

    let mut progress = Progress {
        app,
        transfers,
        id: &job.id,
        pending: 0,
        last: Instant::now(),
        speed: 0.0,
    };
    let mut buf = vec![0u8; CHUNK];

    for file in &plan {
        if upload {
            // When resuming, a destination that is already the full size was
            // finished last time, and the file that was cut off continues.
            let mut offset = 0;
            if resuming {
                if let Ok(meta) = sftp.metadata(file.remote.as_str()).await {
                    let have = meta.size.unwrap_or(0);
                    if have == file.size
                        && file.mtime.is_some()
                        && meta.mtime.map(|m| m as u64) == file.mtime
                    {
                        progress.skip(have);
                        progress.file_done();
                        continue;
                    }
                    if resume_from == Some(file.remote.as_str()) && have < file.size {
                        offset = have;
                    }
                }
            }
            let mut src = tokio::fs::File::open(&file.local).await?;
            ensure_remote_parent(sftp, &file.remote).await?;
            let existed =
                offset > 0 || sftp.try_exists(file.remote.as_str()).await.unwrap_or(false);
            let mut dst = if offset > 0 {
                let mut f = sftp
                    .open_with_flags(file.remote.as_str(), OpenFlags::WRITE)
                    .await
                    .map_err(|e| Error::msg(format!("Could not write {}: {e}", file.remote)))?;
                f.seek(SeekFrom::Start(offset)).await?;
                src.seek(SeekFrom::Start(offset)).await?;
                progress.skip(offset);
                f
            } else {
                sftp.create(file.remote.as_str())
                    .await
                    .map_err(|e| Error::msg(format!("Could not write {}: {e}", file.remote)))?
            };
            *partial.lock() = Some(file.remote.clone());
            *created.lock() = !existed;
            loop {
                let n = src.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                dst.write_all(&buf[..n]).await?;
                progress.add(n as u64);
            }
            // Waits for every outstanding write to be acknowledged.
            dst.shutdown().await?;
            // Keep the modification time, so comparing folders later sees the copy as identical.
            if let Ok(modified) = std::fs::metadata(&file.local).and_then(|m| m.modified()) {
                if let Ok(secs) = modified.duration_since(std::time::UNIX_EPOCH) {
                    let mut attrs = russh_sftp::protocol::FileAttributes::empty();
                    attrs.mtime = Some(secs.as_secs() as u32);
                    attrs.atime = Some(secs.as_secs() as u32);
                    let _ = sftp.set_metadata(file.remote.as_str(), attrs).await;
                }
            }
        } else {
            // Download next to the destination and rename when complete.
            let mut part = file.local.clone().into_os_string();
            part.push(".part");
            let part = PathBuf::from(part);
            let part_name = part.to_string_lossy().into_owned();

            let mut offset = 0;
            if resuming {
                if std::fs::metadata(&file.local).is_ok_and(|m| {
                    m.len() == file.size && file.mtime.is_some() && local_mtime(&m) == file.mtime
                }) {
                    progress.skip(file.size);
                    progress.file_done();
                    continue;
                }
                if resume_from == Some(part_name.as_str()) {
                    offset = std::fs::metadata(&part)
                        .map(|m| m.len())
                        .unwrap_or(0)
                        .min(file.size);
                }
            }
            let mut src = sftp
                .open(file.remote.as_str())
                .await
                .map_err(|e| Error::msg(format!("Could not read {}: {e}", file.remote)))?;
            if let Some(parent) = file.local.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            let mut dst = if offset > 0 {
                src.seek(SeekFrom::Start(offset)).await?;
                progress.skip(offset);
                tokio::fs::OpenOptions::new()
                    .append(true)
                    .open(&part)
                    .await?
            } else {
                tokio::fs::File::create(&part).await?
            };
            *partial.lock() = Some(part_name);
            *created.lock() = true;
            loop {
                let n = src.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                dst.write_all(&buf[..n]).await?;
                progress.add(n as u64);
            }
            dst.flush().await?;
            drop(dst);
            tokio::fs::rename(&part, &file.local).await?;
            if let Ok(meta) = sftp.metadata(file.remote.as_str()).await {
                if let Some(mtime) = meta.mtime {
                    let when = std::time::UNIX_EPOCH + Duration::from_secs(mtime as u64);
                    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&file.local) {
                        let _ = f.set_modified(when);
                    }
                }
            }
        }
        *partial.lock() = None;
        progress.file_done();
    }
    Ok(())
}

async fn scan_local(
    sftp: &SftpSession,
    local: &Path,
    remote: &str,
    is_dir: bool,
    plan: &mut Vec<FilePlan>,
) -> Result<()> {
    if !is_dir {
        let meta = tokio::fs::metadata(local).await?;
        plan.push(FilePlan {
            local: local.to_path_buf(),
            remote: remote.to_string(),
            size: meta.len(),
            mtime: local_mtime(&meta),
        });
        return Ok(());
    }
    // Linked folders are followed, but each real folder only once, so a link
    // pointing back up the tree can't loop forever.
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![(local.to_path_buf(), remote.to_string())];
    while let Some((dir, remote_dir)) = stack.pop() {
        if !seen.insert(std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone())) {
            continue;
        }
        if !sftp.try_exists(remote_dir.as_str()).await.unwrap_or(false) {
            sftp.create_dir(remote_dir.as_str())
                .await
                .map_err(|e| Error::msg(format!("Could not create {remote_dir}: {e}")))?;
        }
        let mut items = tokio::fs::read_dir(&dir).await?;
        while let Some(item) = items.next_entry().await? {
            let name = item.file_name().to_string_lossy().into_owned();
            let target = join_remote(&remote_dir, &name);
            // metadata() follows links: a linked folder is uploaded as a folder.
            let meta = match tokio::fs::metadata(item.path()).await {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.is_dir() {
                stack.push((item.path(), target));
            } else {
                plan.push(FilePlan {
                    local: item.path(),
                    remote: target,
                    size: meta.len(),
                    mtime: local_mtime(&meta),
                });
            }
        }
    }
    Ok(())
}

async fn scan_remote(
    sftp: &SftpSession,
    remote: &str,
    local: &Path,
    is_dir: bool,
    plan: &mut Vec<FilePlan>,
) -> Result<()> {
    if !is_dir {
        let meta = sftp.metadata(remote).await?;
        plan.push(FilePlan {
            local: local.to_path_buf(),
            remote: remote.to_string(),
            size: meta.size.unwrap_or(0),
            mtime: meta.mtime.map(|m| m as u64),
        });
        return Ok(());
    }
    let mut stack = vec![(remote.to_string(), local.to_path_buf())];
    while let Some((dir, local_dir)) = stack.pop() {
        tokio::fs::create_dir_all(&local_dir).await?;
        for item in sftp.read_dir(dir.as_str()).await? {
            let name = item.file_name();
            // A name from the server must stay inside the destination folder.
            if !crate::files::safe_local_name(&name) {
                continue;
            }
            let source = join_remote(&dir, &name);
            let meta = item.metadata();
            if meta.is_dir() {
                stack.push((source, local_dir.join(&name)));
            } else if meta.is_symlink() {
                // Copy what a link points at when it is a regular file; skip linked
                // directories so a loop on the server can't recurse forever.
                if let Ok(target) = sftp.metadata(source.as_str()).await {
                    if !target.is_dir() {
                        plan.push(FilePlan {
                            local: local_dir.join(&name),
                            remote: source,
                            size: target.size.unwrap_or(0),
                            mtime: target.mtime.map(|m| m as u64),
                        });
                    }
                }
            } else {
                plan.push(FilePlan {
                    local: local_dir.join(&name),
                    remote: source,
                    size: meta.size.unwrap_or(0),
                    mtime: meta.mtime.map(|m| m as u64),
                });
            }
        }
    }
    Ok(())
}
