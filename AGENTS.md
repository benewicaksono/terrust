# AGENTS.md — working on Terrust

Context for AI coding assistants (and humans) changing this codebase. Read this
before making changes; it explains how the pieces fit and the conventions that
keep them working.

## What Terrust is

A desktop SSH client: terminals, an SFTP file browser, a transfer queue,
systemd/Docker/process/firewall/cron management, monitoring, port forwards,
alerts and encrypted backups. Tauri 2 app: a **Rust core** (`src-tauri/`) and a
**Svelte 5 + TypeScript interface** (`src/`) rendered by the system WebView.

## Commands

```sh
npm install
npm run tauri dev        # run the app with hot reload (Rust rebuilds on save)
npm run check            # svelte-check: must report 0 errors and 0 warnings
cd src-tauri && cargo check && cargo clippy   # Rust must build without warnings
npm run tauri build      # release build + installer (src-tauri/target/release/bundle/)
```

There is no automated UI test suite yet. Verify behaviour by running the app
against a real SSH server; a throwaway one is easy with Docker:

```sh
docker run -d --name ssh-test -p 127.0.0.1:2222:2222 \
  -e PASSWORD_ACCESS=true -e USER_NAME=tester -e USER_PASSWORD=secret \
  -e SUDO_ACCESS=true linuxserver/openssh-server
```

For systemd features use an image that runs systemd (for example
`jrei/systemd-ubuntu` with `--privileged --cgroupns=host -v /sys/fs/cgroup:/sys/fs/cgroup:rw`)
and install `openssh-server` in it; remove `/run/nologin` or PAM refuses logins.

## Architecture

### Rust core (`src-tauri/src/`)

| Module | Responsibility |
| --- | --- |
| `lib.rs` | Every `#[tauri::command]`, window creation, tray, app state registration. Commands are thin: validate, call a module, map errors. |
| `ssh.rs` | `connect()` (and `connect_quiet()` for background use): TCP or jump-host transport, host-key check against `known_hosts.json`, password / keyboard-interactive / key auth. `Connected` owns the `Handle` **and** its jump chain — dropping it closes everything. `exec`, `exec_for`, `sudo_password`, `open_sftp` (SFTP through sudo when the profile asks). |
| `term.rs` | Terminal sessions owned by the backend, not by a window: SSH (with auto `sudo -su`, a startup command, and reconnect with back-off) and local PTYs. Output goes to a bounded scrollback and to whichever window is attached; optional plain-text recording. |
| `files.rs` | SFTP sessions (`Browsers`/`Remote`), listing, recursive delete, chmod/chown, previews, the editor's read/write with change detection, remote search, folder trees for compare. `Remote::run` executes a program as the same user the browser works as. `shell_quote` lives here. Copying on the server (`copy_remote`) runs `cp` there through `COPY_SCRIPT`, in rounds because servers limit the length of one command; stopping it removes only what it had half made. |
| `transfer.rs` | The queue: three workers, per-profile cached connections, pause/resume/cancel, partial files, preserving modification times, creating missing parent folders. |
| `services.rs` | Two roles: systemd (list/show/actions/unit files/journal) **and** the general "host session" (`exec`, `stream`) used by the Server, Docker and Fleet views. `admin()` runs as root (directly, or through sudo with the password fed on stdin). |
| `tunnel.rs` | Local port forwards over `direct-tcpip`, reconnecting lazily. |
| `alerts.rs` | Background loop for profiles with `watch: true`: failed units, full disks, unreachable hosts → desktop notifications + `alerts` event. Never prompts (uses `connect_quiet`). |
| `store.rs` | Profiles (`profiles.json`), projects (`folders.json`), snippets; secrets in the OS keyring under service `terrust`, key `"<profile id>:password"` / `":passphrase"`. |
| `lock.rs` | Master password (PBKDF2-HMAC-SHA256, 600k iterations) gating sensitive commands; encrypted backups (AES-256-GCM, random salt + nonce per file). |
| `backdrop.rs` | The blur behind a see-through window (Windows only): a composition layer under the page. Windows fixes the blur radius; the strength is the layer’s opacity. Failures are ignored, it is decoration. |
| `keys.rs` · `import.rs` · `edit.rs` · `tunnel.rs` · `prompt.rs` | SSH key generation/listing · WinSCP/PuTTY/ssh-config import · external editor & opening files · port forwards · asking the person a question from the backend (host key, password) and waiting for the answer. |

Events the core emits (listen in `state.svelte.ts`): `profiles:changed`,
`snippets:changed`, `transfers`, `transfer:progress`, `term:exit`, `prompt`,
`prompt:done`, `tunnels`, `alerts`, `lock`, `edit:saved`.

### Interface (`src/`)

- `lib/state.svelte.ts` — the single `ui` state object (`$state`), tab types
  (`TermTab`, `FilesTab`, `EditorTab`, `ServicesTab`, `ServerTab`, `FleetTab`),
  dialogs/toasts/menus, settings (persisted in `localStorage`), startup and
  unlock flow, tab restore.
- `lib/api.ts` — one typed wrapper per Tauri command. Add new commands here.
  Tauri maps camelCase JS argument names to snake_case Rust parameters.
- `lib/themes.ts` — the dark and light themes and the terminal colours.
  `applyTheme()` in `state.svelte.ts` turns the choice into CSS variables.
- `lib/focus.ts` — `use:takeFocus` for anything that opens over the window.
- `lib/host.ts` — `Host`: a command session on a server with one automatic
  reconnect; `shq()` quotes values for a POSIX shell.
- `lib/components/` — one component per view. Sheets (modal panels) use
  `Sheet.svelte`; shared view styles (`.sv-*` classes) are in `src/app.css`.

## Conventions

- **Shell commands built from data must quote it.** Rust: `files::shell_quote`;
  TypeScript: `shq()`. systemd unit names go through `services::valid_unit`.
  Commands run as root via `Services::exec(..., sudo=true)` are wrapped in
  `sh -c '…'` so `&&`, pipes and builtins all run as root.
- **Never put secrets on a command line.** Passwords go on stdin (`sudo -S -p ''`)
  or into the keyring. Don't log them or include them in errors or events.
- **Background work never prompts.** Use `ssh::connect_quiet` outside a
  person-initiated action.
- **Errors:** Rust returns `error::Result<T>`; messages are shown to people, so
  write them as plain sentences. A lost connection is reported as
  `SESSION_CLOSED: …`; the interface reconnects once and retries (`Host`,
  `FilePane.remote()`, `EditorView.onServer()`).
- **Locks:** `parking_lot::Mutex` must never be held across `.await`; use
  `tokio::sync::Mutex` when a lock spans an await.
- **Svelte 5 runes only** (`$state`, `$derived`, `$effect`, `$props`). Views that
  poll must stop their timers/streams in `onDestroy` or the effect cleanup.
  Hidden tabs stay mounted; check the `active` prop before polling.
- **UI copy:** sentence case, plain words, curly quotes (“ ”) and ellipses (…)
  in visible text. Destructive actions ask first with `confirmDialog({ danger: true })`.
- **Look and feel:** macOS-like visuals (sheets, segmented controls, SF-style
  icons in `Icon.svelte`) with Windows-style window controls at the top right.
  Respect `prefers-reduced-motion`; colours come from CSS variables in `app.css`
  so every theme works, dark and light.
- **See-through windows:** paint large areas with `--surface-window`,
  `--surface-chrome`, `--surface-sidebar` or `--surface-card`, and only once —
  two layers on top of each other look more solid than the person asked for.
  Menus, sheets and popovers use the `--bg-*` colours and stay solid; headers
  that rows scroll under use `--surface-sticky`.
- **Panels over the window** (sheets, dialogs, menus) must take the keyboard with
  `use:takeFocus`, so a key such as Delete never reaches the view behind.
- Keep `npm run check` at 0 errors / 0 warnings and `cargo check` warning-free.

## Gotchas

- Windows Git Bash rewrites Unix paths in arguments (e.g. Docker `-v /sys/...`);
  set `MSYS_NO_PATHCONV=1` when scripting.
- Running a second dev instance while an installed Terrust is open can fail to
  create the WebView; set `WEBVIEW2_USER_DATA_FOLDER` to a separate folder.
- `russh-sftp`'s `setstat` always sends uid and gid together — fill in the
  current value for the one you aren't changing (see `files::set_attributes`).
- The Inter font turns `128x128` into `128×128` unless contextual alternates are
  off (done globally in `app.css`); keep it that way for file and host names.
