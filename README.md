<p align="center">
  <img src="design/logo.svg" width="112" height="112" alt="Terrust logo">
</p>

<h1 align="center">Terrust</h1>

<p align="center">
  A lightweight SSH client for people who look after servers: terminals, file transfer,<br>
  systemd, Docker and monitoring — in one window, with a macOS-inspired interface.
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <img alt="Built with Rust and Tauri 2" src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-orange.svg">
  <img alt="Platform: Windows" src="https://img.shields.io/badge/platform-Windows-lightgrey.svg">
</p>

<p align="center">
  <img src="docs/screenshots/fleet.png" alt="Terrust showing the Fleet view of a project: three servers with their load, memory, disk and failed services, and a box to run a command on all of them" width="860">
</p>

---

Terrust replaces the usual mix of a terminal, WinSCP and a browser tab of
dashboards. The core is Rust ([Tauri 2](https://tauri.app)); the interface is
Svelte rendered by the system WebView, so no browser engine is bundled. The
installer is under 3 MB and the app uses roughly 30 MB of memory.

> **Status:** early but in daily use. Windows 11 is the tested platform.
> macOS and Linux should work — the code has paths for both — but haven't been
> tested yet. Reports and fixes are very welcome.

## Features

### Terminals
- SSH and local terminals as **tabs**; **drag tabs** left or right to reorder
  them (the strip scrolls when it is full); **split** a tab into up to four
  panes; move a tab to **its own window** with the session still running.
- **Find** in the scrollback, **zoom**, **click to move the cursor** in nano and
  similar editors, and **automatic reconnection** when a connection drops.
- **Snippets** for commands you type often, and **session recording** to a
  plain-text log file.
- Tabs from last time are **reopened** on launch.

### Files
- Two-pane browser — this computer and the server over **SFTP** — with drag and
  drop, rename in place, move, new file/folder, delete, permissions and owner
  (**chmod/chown**), and **bookmarks** per server.
- **Copy and paste files on the server itself** (Ctrl+C / Ctrl+V): the server
  does the copying, so nothing is downloaded and uploaded again. Works for many
  files and whole folders; can be stopped halfway.
- **Quick Look** (Space) for text and images, and a **built-in editor** with
  line numbers, find and go-to-line that saves straight back to the server.
- **Compare folders** and sync the newer side, **compare two files** (diff),
  **search** by name or content on the server, **compress / extract** archives.
- A **transfer queue** that runs in the background: pause and resume (from where
  it stopped), retry, cancel; keeps going from the tray when the window is closed.

### Servers
- **Server dashboard:** CPU, memory, GPU (NVIDIA and Jetson), network, disks and
  temperatures; a **process list** with kill and renice; **Docker** containers
  with live logs, shell, inspect, images and clean-up; **listening ports and
  the ufw firewall**; the **crontab** with a plain-language schedule.
- **systemd services:** status, start/stop/restart, enable at boot, mask, live
  **journal** with search, and create/edit/delete unit files. The scripts and
  environment files a service uses open in the editor as root.
- **Fleet view** per project: every server's health at a glance, and **run a
  command on many servers** at once.
- **Alerts:** watched servers are checked in the background and a desktop
  notification appears when a service fails, a disk fills up or a server stops
  answering.

### Connections
- Saved connections in **nested projects**; password or key sign-in (OpenSSH,
  encrypted keys, PuTTY `.ppk`); **sudo** with the saved password.
- **Import** from WinSCP (folders and saved passwords), PuTTY and `~/.ssh/config`.
- **Jump hosts** (like `ssh -J`) and **port-forward tunnels**.
- **SSH key manager:** create Ed25519 keys and install them on many servers.
- Optional **master password** with auto-lock, and **encrypted backups** for
  moving to another computer.

### Appearance
- Six **dark** and six **light themes**; dark, light, or following the system.
- A **see-through window** with adjustable transparency and, on Windows, an
  adjustable blur of what is behind it.

## Screenshots

| | |
| :---: | :---: |
| <img src="docs/screenshots/terminal.png" alt="An SSH terminal tab connected to a server, with projects of saved connections in the sidebar" width="420"><br>**Terminal** — SSH tabs, projects in the sidebar | <img src="docs/screenshots/files.png" alt="The two-pane file browser: this computer on the left, the server's home folder on the right" width="420"><br>**Files** — this computer and the server side by side |
| <img src="docs/screenshots/server-overview.png" alt="The server dashboard showing CPU, memory, network and disk usage with live charts" width="420"><br>**Server dashboard** — live CPU, memory, network and disks | <img src="docs/screenshots/new-connection.png" alt="The New Connection sheet with host, username, sign-in method, jump host, tunnels, alerts and sudo options" width="420"><br>**New connection** — password or key, jump host, tunnels, sudo |
| <img src="docs/screenshots/welcome.png" alt="The welcome screen with buttons for a new connection, a local terminal and import, and a list of shortcuts" width="420"><br>**Welcome** — start a connection, a local shell or an import | <img src="docs/screenshots/local-terminal.png" alt="A local PowerShell terminal tab" width="420"><br>**Local terminal** — PowerShell (or your shell) in a tab |

The screenshots use a demo server with made-up data.

## Install

Download the latest installer from the
[Releases](../../releases) page and run it. It installs for the current user;
no administrator rights are needed.

To build it yourself, see [Development](#development).

## Shortcuts

| Action | Keys |
| --- | --- |
| New tab (same server) / close tab | Ctrl+T / Ctrl+W ¹ |
| New local terminal | Ctrl+Shift+T |
| Close tab or the focused split | Ctrl+Shift+W |
| Next / previous tab · tab 1–9 | Ctrl+Tab / Ctrl+Shift+Tab · Alt+1…9 |
| Quick Open (servers and commands) | Ctrl+Shift+P |
| New connection · import connections | Ctrl+Shift+O · Ctrl+Shift+I |
| Split right / down | Ctrl+Shift+D / Ctrl+Shift+E |
| Find in terminal | Ctrl+Shift+F |
| Zoom terminal text | Ctrl + / Ctrl − / Ctrl 0 |
| Copy / paste in a terminal | Ctrl+C (with a selection) / Ctrl+V |
| Copy / cut / paste files | Ctrl+C / Ctrl+X / Ctrl+V |
| Quick Look · edit a file | Space · F4 |
| Save / find / go to line (editor) | Ctrl+S / Ctrl+F / Ctrl+G |
| Transfers · sidebar · new window · settings | Ctrl+Shift+J · Ctrl+Shift+B · Ctrl+Shift+N · Ctrl+, |

¹ Can be turned off in Settings so the shell receives Ctrl+T and Ctrl+W.

## Where your data lives

| What | Where |
| --- | --- |
| Connections, projects, snippets, trusted host keys | `%APPDATA%\terrust\` (JSON files, no secrets) |
| Passwords and key passphrases | Windows Credential Manager (Keychain on macOS, Secret Service on Linux) |
| Master password (if set) | `%APPDATA%\terrust\lock.json` — a PBKDF2 hash only |

Nothing is sent anywhere except to the servers you connect to. The first
connection to a server asks you to confirm its host key; if the key later
changes, Terrust warns before connecting.

## Development

Requirements: Rust (stable), Node.js 20+, and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your platform
(on Windows: the MSVC build tools and WebView2, which Windows 11 already has).

```sh
npm install
npm run tauri dev      # run with hot reload
npm run check          # type-check the interface
npm run tauri build    # optimized build and installer
```

The installer ends up in `src-tauri/target/release/bundle/`.

### Project layout

```
src/                    Interface (Svelte 5 + TypeScript)
  App.svelte            Window shell, keyboard shortcuts, sheets
  lib/state.svelte.ts   Tabs, dialogs, settings, startup/unlock, events from the core
  lib/api.ts            Typed wrappers for every Tauri command
  lib/themes.ts         Dark and light themes, terminal colours
  lib/host.ts           Command sessions on a server (+ shell quoting)
  lib/components/       Views: terminal, files, editor, services, server, fleet, sheets
src-tauri/src/          Core (Rust)
  ssh.rs                Connecting, jump hosts, host keys, authentication, sudo
  term.rs               SSH and local terminal sessions, reconnect, recording
  files.rs              SFTP browsing, copying, search, previews, permissions, editor I/O
  transfer.rs           The transfer queue (pause/resume, folder trees)
  services.rs           systemd, the journal, and general command sessions
  tunnel.rs             Port forwards
  alerts.rs             Background checks and notifications
  keys.rs · lock.rs     SSH keys · master password and encrypted backups
  store.rs · import.rs  Saved connections · import from WinSCP/PuTTY/ssh config
  backdrop.rs           Blur behind a see-through window (Windows)
  lib.rs                Tauri commands, windows, tray
design/logo.svg         App icon source (regenerate icons with `npm run tauri icon design/logo.svg`)
```

[AGENTS.md](AGENTS.md) has a deeper tour of the architecture and conventions —
useful for human contributors and AI coding assistants alike.

## Contributing

Bug reports, ideas and pull requests are welcome. Please read
[CONTRIBUTING.md](CONTRIBUTING.md) first, and report security problems
privately as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
