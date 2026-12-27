mod alerts;
mod backdrop;
mod edit;
mod error;
mod files;
mod import;
mod keys;
mod lock;
mod prompt;
mod services;
mod ssh;
mod store;
mod term;
mod transfer;
mod tunnel;

use alerts::{AlertState, Alerts};
use error::{Error, Result};
use files::{guarded, Browsers, CopyItem, Entry, Opened, Preview, TextFile};
use lock::Lock;
use prompt::{PromptRequest, Prompts};
use services::{Services, Unit, UnitFile};
use std::path::Path;
use std::sync::Arc;
use store::{Profile, ProfileInput, Snippet};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use term::{TermInfo, Terminals};
use transfer::{Job, NewJob, Transfers};
use tunnel::{TunnelInfo, Tunnels};

type Terms<'a> = State<'a, Arc<Terminals>>;
type Queue<'a> = State<'a, Arc<Transfers>>;
type Tun<'a> = State<'a, Arc<Tunnels>>;
type Locked<'a> = State<'a, Lock>;

// ---- profiles ---------------------------------------------------------------

#[tauri::command]
fn profile_list(lock: Locked) -> Result<Vec<Profile>> {
    lock.ensure_unlocked()?;
    store::list()
}

#[tauri::command]
fn profile_save(app: AppHandle, lock: Locked, input: ProfileInput) -> Result<Profile> {
    lock.ensure_unlocked()?;
    let saved = store::save(input)?;
    let _ = app.emit("profiles:changed", ());
    Ok(saved)
}

#[tauri::command]
fn profile_delete(app: AppHandle, alerts: State<Arc<Alerts>>, id: String) -> Result<()> {
    alerts.forget(&app, &id);
    store::delete(&id)?;
    let _ = app.emit("profiles:changed", ());
    Ok(())
}

#[tauri::command]
fn profile_duplicate(app: AppHandle, lock: Locked, id: String) -> Result<Profile> {
    lock.ensure_unlocked()?;
    let copy = store::duplicate(&id)?;
    let _ = app.emit("profiles:changed", ());
    Ok(copy)
}

#[tauri::command]
fn profile_move(app: AppHandle, id: String, group: String) -> Result<()> {
    store::profile_move(&id, &group)?;
    let _ = app.emit("profiles:changed", ());
    Ok(())
}

#[tauri::command]
fn folder_list() -> Result<Vec<String>> {
    store::folders()
}

#[tauri::command]
fn folder_create(app: AppHandle, path: String) -> Result<String> {
    let created = store::folder_create(&path)?;
    let _ = app.emit("profiles:changed", ());
    Ok(created)
}

#[tauri::command]
fn folder_rename(app: AppHandle, from: String, to: String) -> Result<()> {
    store::folder_rename(&from, &to)?;
    let _ = app.emit("profiles:changed", ());
    Ok(())
}

#[tauri::command]
fn folder_delete(app: AppHandle, path: String) -> Result<()> {
    store::folder_delete(&path)?;
    let _ = app.emit("profiles:changed", ());
    Ok(())
}

// ---- prompts ----------------------------------------------------------------

#[tauri::command]
fn prompt_answer(prompts: State<Prompts>, id: String, value: Option<String>) {
    prompts.answer(&id, value);
}

#[tauri::command]
fn prompt_pending(prompts: State<Prompts>) -> Vec<PromptRequest> {
    prompts.pending()
}

// ---- terminals --------------------------------------------------------------

#[tauri::command]
fn term_open_ssh(
    app: AppHandle,
    terms: Terms,
    lock: Locked,
    profile_id: String,
    cols: u16,
    rows: u16,
    initial: Option<String>,
) -> Result<String> {
    lock.ensure_unlocked()?;
    let profile = store::get(&profile_id)?;
    Ok(terms.open_ssh(
        &app,
        profile,
        cols,
        rows,
        initial.filter(|c| !c.trim().is_empty()),
    ))
}

#[tauri::command]
fn term_open_local(
    app: AppHandle,
    terms: Terms,
    lock: Locked,
    cols: u16,
    rows: u16,
) -> Result<String> {
    lock.ensure_unlocked()?;
    terms.open_local(&app, cols, rows)
}

#[tauri::command]
fn term_attach(
    terms: Terms,
    lock: Locked,
    id: String,
    sink: Channel<InvokeResponseBody>,
) -> Result<TermInfo> {
    lock.ensure_unlocked()?;
    terms.attach(&id, sink)
}

#[tauri::command]
fn term_info(terms: Terms, id: String) -> Result<TermInfo> {
    terms.info(&id)
}

#[tauri::command]
fn term_write(terms: Terms, lock: Locked, id: String, data: String) -> Result<()> {
    lock.ensure_unlocked()?;
    terms.write(&id, data.as_bytes())
}

#[tauri::command]
fn term_resize(terms: Terms, id: String, cols: u16, rows: u16) -> Result<()> {
    terms.resize(&id, cols, rows)
}

#[tauri::command]
fn term_close(terms: Terms, id: String) {
    terms.close(&id);
}

// ---- remote files -----------------------------------------------------------

#[tauri::command]
async fn fs_open(
    app: AppHandle,
    browsers: State<'_, Browsers>,
    lock: Locked<'_>,
    profile_id: String,
    as_root: Option<bool>,
) -> Result<Opened> {
    lock.ensure_unlocked()?;
    let mut profile = store::get(&profile_id)?;
    // Browse and save as root (through sudo) regardless of the connection's own setting.
    if as_root.unwrap_or(false) && profile.username != "root" {
        profile.sudo = true;
        profile.sudo_user = "root".into();
    }
    browsers.open(&app, &profile).await
}

/// `systemctl daemon-reload` over a file session's connection, after a unit file was edited.
#[tauri::command]
async fn fs_daemon_reload(
    app: AppHandle,
    browsers: State<'_, Browsers>,
    id: String,
    profile_id: String,
) -> Result<()> {
    let remote = browsers.get(&id)?;
    let profile = store::get(&profile_id)?;
    let (code, out) = if profile.username == "root" {
        ssh::exec(&remote.conn.handle, "systemctl daemon-reload 2>&1", None).await?
    } else {
        match ssh::sudo_password(
            &app,
            &remote.conn,
            &profile.username,
            "root",
            "reload systemd",
        )
        .await?
        {
            None => {
                ssh::exec(
                    &remote.conn.handle,
                    "sudo -n systemctl daemon-reload 2>&1",
                    None,
                )
                .await?
            }
            Some(pw) => {
                ssh::exec_sudo(
                    &remote.conn.handle,
                    "systemctl daemon-reload 2>&1",
                    &pw,
                    b"",
                    std::time::Duration::from_secs(60),
                )
                .await?
            }
        }
    };
    if code != 0 {
        return Err(Error::msg(if out.is_empty() {
            "systemctl daemon-reload failed".to_string()
        } else {
            out
        }));
    }
    Ok(())
}

#[tauri::command]
fn fs_alive(browsers: State<Browsers>, id: String) -> bool {
    browsers.get(&id).is_ok()
}

#[tauri::command]
fn fs_close(browsers: State<Browsers>, id: String) {
    browsers.close(&id);
}

#[tauri::command]
async fn fs_list(browsers: State<'_, Browsers>, id: String, path: String) -> Result<Vec<Entry>> {
    let remote = browsers.get(&id)?;
    guarded(&remote, files::list_remote(&remote, &path)).await
}

#[tauri::command]
async fn fs_realpath(browsers: State<'_, Browsers>, id: String, path: String) -> Result<String> {
    let remote = browsers.get(&id)?;
    guarded(&remote, async { Ok(remote.sftp.canonicalize(path).await?) }).await
}

#[tauri::command]
async fn fs_mkdir(browsers: State<'_, Browsers>, id: String, path: String) -> Result<()> {
    let remote = browsers.get(&id)?;
    guarded(&remote, async { Ok(remote.sftp.create_dir(path).await?) }).await
}

#[tauri::command]
async fn fs_rename(
    browsers: State<'_, Browsers>,
    id: String,
    from: String,
    to: String,
) -> Result<()> {
    let remote = browsers.get(&id)?;
    guarded(&remote, async { Ok(remote.sftp.rename(from, to).await?) }).await
}

/// Copy files and folders on the server itself; nothing passes through this
/// computer. `progress` gets the number of finished items. Returns false when
/// it was stopped with `fs_copy_cancel(ticket)`.
#[tauri::command]
async fn fs_copy(
    app: AppHandle,
    browsers: State<'_, Browsers>,
    id: String,
    ticket: String,
    items: Vec<CopyItem>,
    progress: Channel<usize>,
) -> Result<bool> {
    let remote = browsers.get(&id)?;
    let copy = browsers.start_copy(&ticket);
    let report = |done: usize| {
        let _ = progress.send(done);
    };
    files::copy_remote(&app, &remote, &items, &copy.stop, &report).await
}

#[tauri::command]
fn fs_copy_cancel(browsers: State<Browsers>, ticket: String) {
    browsers.stop_copy(&ticket);
}

#[tauri::command]
async fn fs_delete(browsers: State<'_, Browsers>, id: String, paths: Vec<String>) -> Result<()> {
    let remote = browsers.get(&id)?;
    for path in paths {
        files::remove_remote(&remote.sftp, &path)
            .await
            .map_err(|e| Error::msg(format!("Could not delete {path}: {e}")))?;
    }
    Ok(())
}

#[tauri::command]
async fn fs_preview(browsers: State<'_, Browsers>, id: String, path: String) -> Result<Preview> {
    let remote = browsers.get(&id)?;
    guarded(&remote, files::preview_remote(&remote, &path)).await
}

#[tauri::command]
async fn fs_set_attributes(
    browsers: State<'_, Browsers>,
    id: String,
    paths: Vec<String>,
    mode: Option<u32>,
    owner: Option<String>,
    group: Option<String>,
    recursive: bool,
) -> Result<()> {
    let remote = browsers.get(&id)?;
    guarded(
        &remote,
        files::set_attributes(&remote, &paths, mode, owner, group, recursive),
    )
    .await
}

#[tauri::command]
async fn edit_open(
    app: AppHandle,
    browsers: State<'_, Browsers>,
    id: String,
    profile_id: String,
    path: String,
    editor: String,
) -> Result<String> {
    edit::open(&app, &browsers, &id, &profile_id, &path, &editor).await
}

#[tauri::command]
async fn fs_read_text(browsers: State<'_, Browsers>, id: String, path: String) -> Result<TextFile> {
    let remote = browsers.get(&id)?;
    guarded(&remote, files::read_text_remote(&remote, &path)).await
}

#[tauri::command]
async fn fs_write_text(
    browsers: State<'_, Browsers>,
    id: String,
    path: String,
    text: String,
    expected: Option<u64>,
) -> Result<u64> {
    let remote = browsers.get(&id)?;
    guarded(
        &remote,
        files::write_text_remote(&remote, &path, &text, expected),
    )
    .await
}

#[tauri::command]
async fn fs_exists(browsers: State<'_, Browsers>, id: String, path: String) -> Result<bool> {
    let remote = browsers.get(&id)?;
    guarded(&remote, async { Ok(remote.sftp.try_exists(path).await?) }).await
}

// ---- local files ------------------------------------------------------------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalInfo {
    home: String,
    downloads: String,
    roots: Vec<String>,
    separator: String,
}

#[tauri::command]
fn local_info() -> LocalInfo {
    let home = dirs::home_dir().unwrap_or_default();
    LocalInfo {
        downloads: dirs::download_dir()
            .unwrap_or_else(|| home.clone())
            .to_string_lossy()
            .into_owned(),
        home: home.to_string_lossy().into_owned(),
        roots: files::local_roots(),
        separator: std::path::MAIN_SEPARATOR.to_string(),
    }
}

#[tauri::command]
async fn local_list(path: String) -> Result<Vec<Entry>> {
    tauri::async_runtime::spawn_blocking(move || files::list_local(&path))
        .await
        .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
fn local_mkdir(path: String) -> Result<()> {
    Ok(std::fs::create_dir(path)?)
}

#[tauri::command]
fn local_rename(from: String, to: String) -> Result<()> {
    // Windows names ignore case, so "a.txt" -> "A.txt" is a rename, not a clash.
    let case_only = cfg!(windows) && from.to_lowercase() == to.to_lowercase();
    if !case_only && std::path::Path::new(&to).exists() {
        return Err(Error::msg("An item with that name already exists"));
    }
    Ok(std::fs::rename(from, to)?)
}

#[tauri::command]
async fn local_copy(items: Vec<CopyItem>) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        for item in items {
            files::copy_local(Path::new(&item.from), Path::new(&item.to))
                .map_err(|e| Error::msg(format!("Could not copy {}: {e}", item.from)))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
async fn local_delete(paths: Vec<String>) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        for path in paths {
            files::remove_local(&path)
                .map_err(|e| Error::msg(format!("Could not delete {path}: {e}")))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
async fn local_preview(path: String) -> Result<Preview> {
    tauri::async_runtime::spawn_blocking(move || files::preview_local(&path))
        .await
        .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
async fn local_read_text(path: String) -> Result<TextFile> {
    tauri::async_runtime::spawn_blocking(move || files::read_text_local(&path))
        .await
        .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
fn local_write_text(path: String, text: String, expected: Option<u64>) -> Result<u64> {
    files::write_text_local(&path, &text, expected)
}

#[tauri::command]
fn local_exists(path: String) -> bool {
    std::path::Path::new(&path).exists()
}

/// Make or unpack an archive in a local folder with the system's `tar`
/// (bsdtar on Windows 10+, which also handles .zip).
#[tauri::command]
async fn local_archive(
    dir: String,
    extract: bool,
    archive: String,
    names: Vec<String>,
) -> Result<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = std::process::Command::new("tar");
        cmd.current_dir(&dir);
        if extract {
            cmd.arg("-xf").arg(&archive);
        } else {
            // -a picks the format from the name (.zip, .tar.gz, …).
            cmd.arg("-a")
                .arg("-cf")
                .arg(&archive)
                .arg("--")
                .args(&names);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd
            .output()
            .map_err(|e| Error::msg(format!("Could not run tar: {e}")))?;
        let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if out.status.success() {
            Ok(text)
        } else {
            Err(Error::msg(if text.is_empty() {
                "tar failed".to_string()
            } else {
                text
            }))
        }
    })
    .await
    .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
fn local_open(path: String) -> Result<()> {
    edit::open_default(&path)
}

#[tauri::command]
fn local_edit(path: String, editor: String) -> Result<()> {
    edit::launch_editor(&editor, std::path::Path::new(&path))
}

#[tauri::command]
fn local_reveal(path: String) -> Result<()> {
    edit::reveal(&path)
}

/// Whether each path is a directory. Used for files dropped in from the desktop.
#[tauri::command]
fn local_kinds(paths: Vec<String>) -> Vec<bool> {
    paths
        .iter()
        .map(|p| std::path::Path::new(p).is_dir())
        .collect()
}

// ---- transfers --------------------------------------------------------------

#[tauri::command]
fn transfer_enqueue(app: AppHandle, queue: Queue, lock: Locked, items: Vec<NewJob>) -> Result<()> {
    lock.ensure_unlocked()?;
    for item in &items {
        if item.direction == "download" {
            check_download_target(&item.local)?;
        }
    }
    queue.enqueue(&app, items)
}

#[tauri::command]
fn transfer_list(queue: Queue) -> Vec<Job> {
    queue.list()
}

#[tauri::command]
fn transfer_cancel(app: AppHandle, queue: Queue, id: String) {
    queue.cancel(&app, &id);
}

#[tauri::command]
fn transfer_pause(app: AppHandle, queue: Queue, id: String) {
    queue.pause(&app, &id);
}

#[tauri::command]
fn transfer_resume(app: AppHandle, queue: Queue, id: String) {
    queue.resume(&app, &id);
}

#[tauri::command]
fn transfer_retry(app: AppHandle, queue: Queue, id: String) {
    queue.retry(&app, &id);
}

#[tauri::command]
fn transfer_remove(app: AppHandle, queue: Queue, id: String) {
    queue.remove(&app, &id);
}

#[tauri::command]
fn transfer_clear(app: AppHandle, queue: Queue) {
    queue.clear_finished(&app);
}

/// A download target must be a plain absolute path: no "..", no stray ":" —
/// names chosen by the server must not be able to write outside the folder.
fn check_download_target(local: &str) -> Result<()> {
    use std::path::Component;
    let path = std::path::Path::new(local);
    let bad = !path.is_absolute()
        || path.components().any(|c| match c {
            Component::ParentDir | Component::CurDir => true,
            Component::Normal(part) => part.to_string_lossy().contains(':'),
            _ => false,
        });
    if bad {
        return Err(Error::msg(format!(
            "“{local}” isn’t a safe place to save a download"
        )));
    }
    Ok(())
}

// ---- tunnels, snippets, import ----------------------------------------------

#[tauri::command]
async fn tunnel_start(
    app: AppHandle,
    tunnels: Tun<'_>,
    lock: Locked<'_>,
    profile_id: String,
    forward_id: String,
) -> Result<()> {
    lock.ensure_unlocked()?;
    tunnels
        .inner()
        .clone()
        .start(&app, &profile_id, &forward_id)
        .await
}

#[tauri::command]
async fn tunnel_start_auto(
    app: AppHandle,
    tunnels: Tun<'_>,
    lock: Locked<'_>,
    profile_id: String,
) -> Result<()> {
    lock.ensure_unlocked()?;
    tunnels.inner().clone().start_auto(&app, &profile_id).await;
    Ok(())
}

#[tauri::command]
fn tunnel_stop(app: AppHandle, tunnels: Tun, profile_id: String, forward_id: String) {
    tunnels.stop(&app, &profile_id, &forward_id);
}

#[tauri::command]
fn tunnel_list(tunnels: Tun) -> Vec<TunnelInfo> {
    tunnels.list()
}

#[tauri::command]
fn snippet_list(lock: Locked) -> Result<Vec<Snippet>> {
    lock.ensure_unlocked()?;
    store::snippets()
}

#[tauri::command]
fn snippet_save(app: AppHandle, snippet: Snippet) -> Result<Snippet> {
    let saved = store::snippet_save(snippet)?;
    let _ = app.emit("snippets:changed", ());
    Ok(saved)
}

#[tauri::command]
fn snippet_delete(app: AppHandle, id: String) -> Result<()> {
    store::snippet_delete(&id)?;
    let _ = app.emit("snippets:changed", ());
    Ok(())
}

#[tauri::command]
async fn import_scan(lock: Locked<'_>) -> Result<Vec<import::Candidate>> {
    lock.ensure_unlocked()?;
    tauri::async_runtime::spawn_blocking(import::scan)
        .await
        .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
async fn import_apply(
    app: AppHandle,
    lock: Locked<'_>,
    keys: Vec<String>,
    project: String,
) -> Result<usize> {
    lock.ensure_unlocked()?;
    let count = tauri::async_runtime::spawn_blocking(move || import::apply(&keys, &project))
        .await
        .map_err(|e| Error::msg(e.to_string()))??;
    let _ = app.emit("profiles:changed", ());
    Ok(count)
}

// ---- systemd services --------------------------------------------------------

type Svc<'a> = State<'a, Services>;

#[tauri::command]
async fn svc_open(
    app: AppHandle,
    svc: Svc<'_>,
    lock: Locked<'_>,
    profile_id: String,
    require_systemd: Option<bool>,
) -> Result<String> {
    lock.ensure_unlocked()?;
    svc.open(&app, &profile_id, require_systemd.unwrap_or(true))
        .await
}

#[tauri::command]
fn svc_close(svc: Svc, id: String) {
    svc.close(&id);
}

#[tauri::command]
async fn svc_list(svc: Svc<'_>, id: String) -> Result<Vec<Unit>> {
    svc.list(&id).await
}

#[tauri::command]
async fn svc_show(
    svc: Svc<'_>,
    id: String,
    unit: String,
) -> Result<std::collections::HashMap<String, String>> {
    svc.show(&id, &unit).await
}

#[tauri::command]
async fn svc_action(
    svc: Svc<'_>,
    id: String,
    unit: Option<String>,
    action: String,
) -> Result<String> {
    svc.action(&id, unit.as_deref(), &action).await
}

#[tauri::command]
async fn svc_read_unit(svc: Svc<'_>, id: String, unit: String) -> Result<UnitFile> {
    svc.read_unit(&id, &unit).await
}

#[tauri::command]
async fn svc_write_unit(
    svc: Svc<'_>,
    id: String,
    unit: String,
    text: String,
    enable: bool,
    start: bool,
) -> Result<()> {
    svc.write_unit(&id, &unit, &text, enable, start).await
}

#[tauri::command]
async fn svc_delete_unit(svc: Svc<'_>, id: String, unit: String) -> Result<()> {
    svc.delete_unit(&id, &unit).await
}

#[tauri::command]
async fn svc_logs(
    svc: Svc<'_>,
    id: String,
    unit: String,
    lines: u32,
    since: String,
) -> Result<String> {
    svc.logs(&id, &unit, lines, &since).await
}

#[tauri::command]
async fn svc_follow(
    svc: Svc<'_>,
    id: String,
    unit: String,
    sink: Channel<String>,
) -> Result<String> {
    svc.follow(&id, &unit, sink).await
}

#[tauri::command]
fn svc_unfollow(svc: Svc, follow_id: String) {
    svc.unfollow(&follow_id);
}

// ---- host commands, files, recording ------------------------------------------------

#[derive(serde::Serialize)]
struct Ran {
    code: u32,
    out: String,
}

#[tauri::command]
async fn svc_exec(
    svc: Svc<'_>,
    id: String,
    cmd: String,
    sudo: bool,
    input: Option<String>,
) -> Result<Ran> {
    let (code, out) = svc
        .exec(&id, &cmd, sudo, input.as_deref().unwrap_or(""))
        .await?;
    Ok(Ran { code, out })
}

#[tauri::command]
async fn svc_stream(
    svc: Svc<'_>,
    id: String,
    cmd: String,
    sudo: bool,
    sink: Channel<String>,
) -> Result<String> {
    svc.stream(&id, &cmd, sudo, sink).await
}

#[tauri::command]
fn svc_is_root(svc: Svc, id: String) -> Result<bool> {
    svc.is_root(&id)
}

#[tauri::command]
async fn fs_run(
    app: AppHandle,
    browsers: State<'_, Browsers>,
    id: String,
    cwd: String,
    argv: Vec<String>,
) -> Result<Ran> {
    let remote = browsers.get(&id)?;
    let (code, out) = guarded(&remote, remote.run(&app, &cwd, &argv)).await?;
    Ok(Ran { code, out })
}

#[tauri::command]
async fn fs_search(
    app: AppHandle,
    browsers: State<'_, Browsers>,
    id: String,
    dir: String,
    query: String,
    content: bool,
) -> Result<Vec<String>> {
    let remote = browsers.get(&id)?;
    guarded(
        &remote,
        files::search_remote(&app, &remote, &dir, &query, content),
    )
    .await
}

#[tauri::command]
async fn fs_tree(
    browsers: State<'_, Browsers>,
    id: String,
    dir: String,
) -> Result<Vec<files::TreeFile>> {
    let remote = browsers.get(&id)?;
    guarded(&remote, files::tree_remote(&remote, &dir)).await
}

#[tauri::command]
async fn local_tree(dir: String) -> Result<Vec<files::TreeFile>> {
    tauri::async_runtime::spawn_blocking(move || files::tree_local(&dir))
        .await
        .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
fn term_record_start(terms: Terms, id: String, path: String) -> Result<()> {
    terms.record_start(&id, &path)
}

#[tauri::command]
fn term_record_stop(terms: Terms, id: String) -> Result<()> {
    terms.record_stop(&id)
}

// ---- keys, alerts, lock, backup -------------------------------------------------

#[tauri::command]
fn keys_list() -> Result<Vec<keys::KeyInfo>> {
    keys::list()
}

#[tauri::command]
fn keys_generate(name: String, comment: String, passphrase: String) -> Result<keys::KeyInfo> {
    keys::generate(&name, &comment, &passphrase)
}

#[tauri::command]
fn profile_set_bookmarks(app: AppHandle, id: String, bookmarks: Vec<String>) -> Result<()> {
    store::set_bookmarks(&id, bookmarks)?;
    let _ = app.emit("profiles:changed", ());
    Ok(())
}

#[tauri::command]
fn profile_set_watch(
    app: AppHandle,
    alerts: State<Arc<Alerts>>,
    id: String,
    watch: bool,
) -> Result<()> {
    store::set_watch(&id, watch)?;
    if watch {
        alerts.check_now();
    } else {
        alerts.forget(&app, &id);
    }
    let _ = app.emit("profiles:changed", ());
    Ok(())
}

#[tauri::command]
fn alerts_state(alerts: State<Arc<Alerts>>) -> AlertState {
    alerts.state()
}

#[tauri::command]
fn alerts_configure(alerts: State<Arc<Alerts>>, interval_minutes: u64, disk_percent: u8) {
    alerts.configure(interval_minutes, disk_percent);
}

#[tauri::command]
fn alerts_check_now(alerts: State<Arc<Alerts>>) {
    alerts.check_now();
}

#[tauri::command]
fn lock_status(lock: Locked) -> lock::LockStatus {
    lock.status()
}

#[tauri::command]
fn lock_unlock(app: AppHandle, lock: Locked, password: String) -> bool {
    let ok = lock.unlock(&password);
    if ok {
        let _ = app.emit("lock", false);
    }
    ok
}

#[tauri::command]
fn lock_now(app: AppHandle, lock: Locked) {
    lock.lock_now();
    if lock.status().locked {
        let _ = app.emit("lock", true);
    }
}

#[tauri::command]
fn lock_set(lock: Locked, current: String, new: String) -> Result<()> {
    lock.set(&current, &new)
}

#[tauri::command]
async fn backup_export(lock: Locked<'_>, path: String, password: String) -> Result<usize> {
    lock.ensure_unlocked()?;
    tauri::async_runtime::spawn_blocking(move || lock::export(&path, &password))
        .await
        .map_err(|e| Error::msg(e.to_string()))?
}

#[tauri::command]
async fn backup_import(
    app: AppHandle,
    lock: Locked<'_>,
    path: String,
    password: String,
) -> Result<lock::ImportSummary> {
    lock.ensure_unlocked()?;
    let summary = tauri::async_runtime::spawn_blocking(move || lock::import(&path, &password))
        .await
        .map_err(|e| Error::msg(e.to_string()))??;
    let _ = app.emit("profiles:changed", ());
    let _ = app.emit("snippets:changed", ());
    Ok(summary)
}

// ---- windows ----------------------------------------------------------------

fn open_window(app: &AppHandle, adopt: Option<serde_json::Value>) -> Result<WebviewWindow> {
    let label = if app.get_webview_window("main").is_none() {
        "main".to_string()
    } else {
        format!("w-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
    };
    let adopt = adopt.unwrap_or(serde_json::Value::Null);
    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title("Terrust")
        .inner_size(1180.0, 740.0)
        .min_inner_size(760.0, 480.0)
        .decorations(false)
        .shadow(true)
        .visible(false)
        .initialization_script(format!("window.__TERRUST_ADOPT__ = {adopt};"));
    // The interface paints the background, see-through or not (see backdrop.rs).
    #[cfg(not(target_os = "macos"))]
    let builder = builder.transparent(true);
    let window = builder.build()?;
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            backdrop::forget(&label);
        }
    });
    Ok(window)
}

/// Blur what is behind a see-through window: 0 is off, 1 is fully frosted.
#[tauri::command]
fn window_blur(window: WebviewWindow, strength: f64) -> Result<()> {
    backdrop::set(&window, strength)
}

#[tauri::command]
async fn window_new(app: AppHandle, adopt: Option<serde_json::Value>) -> Result<()> {
    open_window(&app, adopt)?;
    Ok(())
}

/// Called when a window is asked to close. With transfers or copies still
/// running in the last window, the app hides to the tray instead of quitting.
#[tauri::command]
fn window_close_request(
    app: AppHandle,
    window: WebviewWindow,
    queue: Queue,
    browsers: State<Browsers>,
) -> &'static str {
    let visible = app
        .webview_windows()
        .values()
        .filter(|w| w.is_visible().unwrap_or(false))
        .count();
    if visible <= 1 && (queue.active() > 0 || browsers.copying()) {
        let _ = window.hide();
        "hidden"
    } else {
        "close"
    }
}

fn show_main(app: &AppHandle) {
    let windows = app.webview_windows();
    if windows.is_empty() {
        let _ = open_window(app, None);
        return;
    }
    for window in windows.values() {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn run() {
    let terminals = Arc::new(Terminals::default());
    let transfers = Arc::new(Transfers::default());
    let alerts = Arc::new(Alerts::default());

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(terminals)
        .manage(transfers.clone())
        .manage(Browsers::default())
        .manage(Prompts::default())
        .manage(Arc::new(Tunnels::default()))
        .manage(Services::default())
        .manage(Lock::new())
        .manage(alerts.clone())
        .setup(move |app| {
            let handle = app.handle().clone();
            transfer::spawn_workers(&handle, transfers.clone());
            alerts.start(&handle);

            let show = MenuItem::with_id(app, "show", "Show Terrust", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray = TrayIconBuilder::with_id("main")
                .tooltip("Terrust")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            open_window(&handle, None)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            profile_list,
            profile_save,
            profile_delete,
            profile_duplicate,
            profile_move,
            folder_list,
            folder_create,
            folder_rename,
            folder_delete,
            prompt_answer,
            prompt_pending,
            term_open_ssh,
            term_open_local,
            term_attach,
            term_info,
            term_write,
            term_resize,
            term_close,
            fs_open,
            fs_alive,
            fs_close,
            fs_list,
            fs_realpath,
            fs_mkdir,
            fs_rename,
            fs_copy,
            fs_copy_cancel,
            fs_delete,
            fs_preview,
            fs_read_text,
            fs_write_text,
            fs_exists,
            fs_daemon_reload,
            local_read_text,
            local_write_text,
            local_exists,
            fs_set_attributes,
            edit_open,
            local_preview,
            local_open,
            local_edit,
            local_reveal,
            transfer_pause,
            transfer_resume,
            tunnel_start,
            tunnel_start_auto,
            tunnel_stop,
            tunnel_list,
            snippet_list,
            snippet_save,
            snippet_delete,
            import_scan,
            svc_open,
            svc_close,
            svc_list,
            svc_show,
            svc_action,
            svc_read_unit,
            svc_write_unit,
            svc_delete_unit,
            svc_logs,
            svc_follow,
            svc_unfollow,
            svc_exec,
            svc_stream,
            svc_is_root,
            fs_run,
            fs_search,
            fs_tree,
            local_tree,
            local_archive,
            term_record_start,
            term_record_stop,
            keys_list,
            keys_generate,
            profile_set_bookmarks,
            profile_set_watch,
            alerts_state,
            alerts_configure,
            alerts_check_now,
            lock_status,
            lock_unlock,
            lock_now,
            lock_set,
            backup_export,
            backup_import,
            import_apply,
            local_info,
            local_list,
            local_mkdir,
            local_rename,
            local_copy,
            local_delete,
            local_kinds,
            transfer_enqueue,
            transfer_list,
            transfer_cancel,
            transfer_retry,
            transfer_remove,
            transfer_clear,
            window_new,
            window_blur,
            window_close_request,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Terrust");
}
