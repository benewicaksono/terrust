import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { pickTheme } from "./themes";
import { api, type AlertState, type CopyItem, type Entry, type Job, type Profile, type PromptRequest, type Snippet, type TunnelInfo } from "./api";

/** One terminal inside a terminal tab. A tab holds one or more side by side. */
export interface TermPane {
  id: string;
  profileId: string | null;
  /** Backend session; null until the pane has opened one. */
  sessionId: string | null;
  alive: boolean;
  /** Typed into the shell once it is ready (e.g. docker exec …). */
  initial?: string;
  /** File the session is being recorded to. */
  recording?: string | null;
}

export interface TermTab {
  id: string;
  kind: "term";
  title: string;
  profileId: string | null;
  panes: TermPane[];
  /** "row": side by side, "column": stacked. */
  split: "row" | "column";
  /** Share of the space each pane takes; sums to 1. */
  sizes: number[];
  focus: string;
}

export interface FilesTab {
  id: string;
  kind: "files";
  title: string;
  profileId: string;
  fsId: string | null;
  /** Browse as root through sudo, whatever the connection's own setting. */
  asRoot?: boolean;
  /** Folder to open first instead of the home folder. */
  startPath?: string;
}

/** A file open in the built-in editor. Saving writes back to where it came from. */
export interface EditorTab {
  id: string;
  kind: "editor";
  title: string;
  side: "local" | "remote";
  path: string;
  profileId: string | null;
  /** SFTP session used for a server file. */
  fsId: string | null;
  /** The session was opened for this tab (and is closed with it), rather than borrowed from a Files tab. */
  ownsFs: boolean;
  /** Current text, null while loading. Lines are joined with "\n" here. */
  text: string | null;
  saved: string;
  /** Line ending the file uses on disk. */
  eol: "\n" | "\r\n";
  savedEol: "\n" | "\r\n";
  mtime: number | null;
  error: string;
  /** Read and save as root through sudo. */
  asRoot: boolean;
  /** A systemd unit file: reload systemd after saving. */
  systemd: boolean;
}

/** systemd services on one server. */
export interface ServicesTab {
  id: string;
  kind: "services";
  title: string;
  profileId: string;
  svcId: string | null;
  selected: string | null;
}

/** Monitoring, processes, Docker, network and cron for one server. */
export interface ServerTab {
  id: string;
  kind: "server";
  title: string;
  profileId: string;
  view: "overview" | "processes" | "docker" | "network" | "cron";
}

/** Every server in a project at a glance, and commands run on many at once. */
export interface FleetTab {
  id: string;
  kind: "fleet";
  title: string;
  profileId: null;
  project: string;
}

export type Tab = TermTab | FilesTab | EditorTab | ServicesTab | ServerTab | FleetTab;

export function isDirty(tab: Tab): boolean {
  return tab.kind === "editor" && tab.text !== null && (tab.text !== tab.saved || tab.eol !== tab.savedEol);
}

export interface MenuItem {
  label?: string;
  icon?: string;
  hint?: string;
  danger?: boolean;
  disabled?: boolean;
  separator?: boolean;
  action?: () => void;
}

export interface DialogSpec {
  id: string;
  kind: "confirm" | "input";
  icon: "question" | "warning" | "lock" | "folder";
  title: string;
  message?: string;
  detail?: string;
  confirm: string;
  danger?: boolean;
  /** A second, safer way to go ahead; the dialog then resolves to "alt". */
  alt?: string;
  value?: string;
  placeholder?: string;
  password?: boolean;
  /** Suggestions offered while typing. */
  options?: string[];
  /** Accept an empty answer (it is returned as ""). */
  allowEmpty?: boolean;
  /** Set when the question comes from the backend rather than this window. */
  promptId?: string;
  resolve: (value: string | null) => void;
}

export type ThemeChoice = "dark" | "light" | "system";

export interface Settings {
  fontSize: number;
  restoreTabs: boolean;
  clickMoves: boolean;
  /** Command for "Edit"; empty picks VS Code, else Notepad. */
  editor: string;
  /** Ctrl+T / Ctrl+W open and close tabs instead of going to the shell. */
  tabKeys: boolean;
  /** Lock after this many idle minutes (0 = never); needs a master password. */
  autoLock: number;
  alertMinutes: number;
  alertDisk: number;
  /** Colours used in dark and in light mode (see themes.ts). */
  darkTheme: string;
  lightTheme: string;
  /** How much of the desktop shows through the window, in percent (0 = solid). */
  transparency: number;
  /** Frost what shows through, and how strongly, in percent. */
  blur: boolean;
  blurLevel: number;
}

export const MAX_TRANSPARENCY = 80;

const defaultSettings: Settings = {
  fontSize: 13,
  restoreTabs: true,
  clickMoves: true,
  editor: "",
  tabKeys: true,
  autoLock: 0,
  alertMinutes: 5,
  alertDisk: 90,
  darkTheme: "graphite",
  lightTheme: "snow",
  transparency: 0,
  blur: true,
  blurLevel: 70,
};

function loadSettings(): Settings {
  try {
    return { ...defaultSettings, ...JSON.parse(localStorage.getItem("settings") ?? "{}") };
  } catch {
    return { ...defaultSettings };
  }
}

/** A file being looked at in the preview sheet. */
export interface PreviewTarget {
  side: "local" | "remote";
  entry: Entry;
  fsId: string | null;
  profileId: string | null;
}

/** Files whose permissions are being edited. */
export interface PermsTarget {
  fsId: string;
  entries: Entry[];
  done: () => void;
}

export const ui = $state({
  tabs: [] as Tab[],
  activeId: null as string | null,
  profiles: [] as Profile[],
  /** Project paths ("Client/Staging") that exist even when empty. */
  folders: [] as string[],
  jobs: [] as Job[],
  tunnels: [] as TunnelInfo[],
  snippets: [] as Snippet[],
  settings: loadSettings(),
  sidebar: localStorage.getItem("sidebar") !== "0",
  theme: (localStorage.getItem("theme") as ThemeChoice) || "dark",
  dark: true,
  /** The colours in use right now. */
  look: pickTheme(true, ""),
  focused: true,
  sheet: null as null | { profile: Profile | null; group?: string },
  palette: false,
  transfersOpen: false,
  importOpen: false,
  settingsOpen: false,
  snippetsOpen: false,
  preview: null as null | PreviewTarget,
  keysOpen: false,
  alertsOpen: false,
  alerts: { issues: [], checked: {}, intervalMinutes: 5, diskPercent: 90 } as AlertState,
  lock: { enabled: false, locked: false },
  /** Open sheets; while there are any, app shortcuts are off. */
  modals: 0,
  /** Side-by-side comparison of two text files. */
  diff: null as null | { left: FileRef; right: FileRef },
  perms: null as null | PermsTarget,
  menu: null as null | { x: number; y: number; items: MenuItem[] },
  dialogs: [] as DialogSpec[],
  toasts: [] as { id: string; text: string; ok?: boolean }[],
  /** Items copied or cut in a file pane, waiting to be pasted. */
  clip: null as null | FileClip,
  /** Copies being made on a server right now. */
  copies: [] as ServerCopy[],
  /** An in-app drag of files from one pane toward the other. */
  drag: null as null | { side: "local" | "remote"; entries: Entry[]; x: number; y: number },
});

const uid = () => crypto.randomUUID();

export interface FileClip {
  mode: "copy" | "cut";
  side: "local" | "remote";
  profileId: string | null;
  entries: Entry[];
}

export interface ServerCopy {
  ticket: string;
  profileId: string;
  label: string;
  done: number;
  total: number;
  stopping: boolean;
}

/** A file on this computer or on a server (through a Files tab's session). */
export interface FileRef {
  side: "local" | "remote";
  path: string;
  fsId: string | null;
  label: string;
}

export function profileLabel(p: Profile): string {
  return p.name || `${p.username}@${p.host}`;
}

export function profileById(id: string | null): Profile | undefined {
  return ui.profiles.find((p) => p.id === id);
}

export function saveSettings(patch: Partial<Settings>) {
  Object.assign(ui.settings, patch);
  localStorage.setItem("settings", JSON.stringify(ui.settings));
  if (["darkTheme", "lightTheme", "transparency", "blur", "blurLevel"].some((key) => key in patch)) applyTheme();
}

// ---- tabs -------------------------------------------------------------------

function newPane(profileId: string | null): TermPane {
  return { id: uid(), profileId, sessionId: null, alive: true };
}

export function openTerminal(profile: Profile | null, options: { initial?: string; title?: string } = {}) {
  const pane = newPane(profile?.id ?? null);
  if (options.initial) pane.initial = options.initial;
  const tab: TermTab = {
    id: uid(),
    kind: "term",
    title: options.title ?? (profile ? profileLabel(profile) : "Local"),
    profileId: profile?.id ?? null,
    panes: [pane],
    split: "row",
    sizes: [1],
    focus: pane.id,
  };
  ui.tabs.push(tab);
  ui.activeId = tab.id;
  if (profile?.forwards.some((f) => f.auto)) api.tunnelStartAuto(profile.id).catch(toast);
}

export function openServer(profile: Profile, view: ServerTab["view"] = "overview") {
  const tab: ServerTab = { id: uid(), kind: "server", title: profileLabel(profile), profileId: profile.id, view };
  ui.tabs.push(tab);
  ui.activeId = tab.id;
}

export function openFleet(project: string) {
  const existing = ui.tabs.find((t) => t.kind === "fleet" && t.project === project);
  if (existing) {
    ui.activeId = existing.id;
    return;
  }
  const tab: FleetTab = { id: uid(), kind: "fleet", title: project.split("/").pop() || project, profileId: null, project };
  ui.tabs.push(tab);
  ui.activeId = tab.id;
}

/** Ctrl+T: a new terminal to the same server as the tab in front (or a local one). */
export function newTabLikeCurrent() {
  const current = activeTab();
  const profile = current?.profileId ? profileById(current.profileId) : undefined;
  openTerminal(profile ?? null);
}

export function openServices(profile: Profile) {
  const tab: ServicesTab = { id: uid(), kind: "services", title: profileLabel(profile), profileId: profile.id, svcId: null, selected: null };
  ui.tabs.push(tab);
  ui.activeId = tab.id;
}

export function openFiles(profile: Profile, options: { path?: string; asRoot?: boolean } = {}) {
  const tab: FilesTab = {
    id: uid(),
    kind: "files",
    title: profileLabel(profile),
    profileId: profile.id,
    fsId: null,
    asRoot: options.asRoot,
    startPath: options.path,
  };
  ui.tabs.push(tab);
  ui.activeId = tab.id;
}

/** Open a file in the built-in editor, or switch to it if it is already open. */
export function openEditor(file: {
  side: "local" | "remote";
  path: string;
  profileId: string | null;
  fsId?: string | null;
  asRoot?: boolean;
}) {
  const existing = ui.tabs.find(
    (t) => t.kind === "editor" && t.side === file.side && t.path === file.path && t.profileId === file.profileId,
  );
  if (existing) {
    ui.activeId = existing.id;
    return;
  }
  const name = file.path.split(/[\\/]/).pop() || file.path;
  const tab: EditorTab = {
    id: uid(),
    kind: "editor",
    title: name,
    side: file.side,
    path: file.path,
    profileId: file.profileId,
    fsId: file.fsId ?? null,
    ownsFs: false,
    text: null,
    saved: "",
    eol: "\n",
    savedEol: "\n",
    mtime: null,
    error: "",
    asRoot: !!file.asRoot,
    systemd:
      file.side === "remote" &&
      /^\/(etc|run|usr\/lib|lib)\/systemd\//.test(file.path) &&
      /\.(service|socket|timer|target|path|mount|conf)$/.test(file.path),
  };
  ui.tabs.push(tab);
  ui.activeId = tab.id;
}

export function tabAlive(tab: Tab): boolean {
  return tab.kind !== "term" || tab.panes.some((p) => p.alive);
}

export function activeTab(): Tab | undefined {
  return ui.tabs.find((t) => t.id === ui.activeId);
}

/** The terminal pane that typing goes to in the active tab. */
export function focusedPane(): TermPane | undefined {
  const tab = activeTab();
  if (tab?.kind !== "term") return undefined;
  return tab.panes.find((p) => p.id === tab.focus) ?? tab.panes[0];
}

export const MAX_PANES = 4;

/** Open another terminal next to the focused one, to the same server. */
export function splitPane(direction: "row" | "column") {
  const tab = activeTab();
  if (tab?.kind !== "term") return;
  if (tab.panes.length >= MAX_PANES) {
    toast(`A tab holds up to ${MAX_PANES} terminals.`);
    return;
  }
  const from = focusedPane();
  if (tab.panes.length === 1) tab.split = direction;
  const pane = newPane(from?.profileId ?? tab.profileId);
  const index = tab.panes.findIndex((p) => p.id === from?.id);
  tab.panes.splice(index + 1, 0, pane);
  tab.sizes = tab.panes.map(() => 1 / tab.panes.length);
  tab.focus = pane.id;
}

export function closePane(tab: TermTab, paneId: string) {
  if (tab.panes.length <= 1) {
    closeTab(tab.id);
    return;
  }
  const index = tab.panes.findIndex((p) => p.id === paneId);
  if (index < 0) return;
  const [pane] = tab.panes.splice(index, 1);
  if (pane.sessionId) api.termClose(pane.sessionId);
  tab.sizes = tab.panes.map(() => 1 / tab.panes.length);
  if (tab.focus === paneId) tab.focus = tab.panes[Math.max(0, index - 1)].id;
}

/** Ctrl+Shift+W: the focused pane when the tab is split, else the tab. */
export function closeFocused() {
  const tab = activeTab();
  if (!tab) return;
  if (tab.kind === "term" && tab.panes.length > 1) closePane(tab, tab.focus);
  else closeTab(tab.id);
}

function releaseTab(tab: Tab) {
  if (tab.kind === "term") tab.panes.forEach((p) => p.sessionId && api.termClose(p.sessionId));
  // Server and Fleet tabs close their own sessions when their view unmounts.
  if (tab.kind === "files" && tab.fsId) api.fsClose(tab.fsId);
  if (tab.kind === "editor" && tab.ownsFs && tab.fsId) api.fsClose(tab.fsId);
  if (tab.kind === "services" && tab.svcId) api.svcClose(tab.svcId);
}

/** Remove a tab from this window. `keepSession` leaves the backend session
 *  running, for when the tab is being handed to another window. */
export function closeTab(id: string, keepSession = false, force = false) {
  const index = ui.tabs.findIndex((t) => t.id === id);
  if (index < 0) return;
  const candidate = ui.tabs[index];
  if (!force && !keepSession && isDirty(candidate)) {
    ui.activeId = candidate.id;
    confirmDialog({
      title: `Close “${candidate.title}” without saving?`,
      message: "Your changes to this file will be lost.",
      confirm: "Don’t Save",
      danger: true,
    }).then((ok) => ok && closeTab(id, false, true));
    return;
  }
  const [tab] = ui.tabs.splice(index, 1);
  if (!keepSession) releaseTab(tab);
  if (ui.activeId === id) {
    ui.activeId = ui.tabs[Math.min(index, ui.tabs.length - 1)]?.id ?? null;
  }
}

export function cycleTab(step: number) {
  if (ui.tabs.length < 2) return;
  const index = ui.tabs.findIndex((t) => t.id === ui.activeId);
  ui.activeId = ui.tabs[(index + step + ui.tabs.length) % ui.tabs.length].id;
}

export async function moveTabToNewWindow(id: string) {
  const tab = ui.tabs.find((t) => t.id === id);
  if (!tab) return;
  await api.windowNew($state.snapshot(tab));
  closeTab(id, true);
}

// ---- snippets ---------------------------------------------------------------

export async function loadSnippets() {
  ui.snippets = await api.snippetList();
}

/** Type a snippet into the focused terminal. */
export function runSnippet(snippet: Snippet) {
  const pane = focusedPane();
  if (!pane?.sessionId || !pane.alive) {
    toast("Open a terminal first, then run the snippet in it.");
    return;
  }
  let text = snippet.command.replace(/\r?\n/g, "\r");
  if (snippet.run && !text.endsWith("\r")) text += "\r";
  api.termWrite(pane.sessionId, text).catch(toast);
}

// ---- session restore ----------------------------------------------------------

interface SavedTab {
  kind: "term" | "files" | "editor" | "services" | "server" | "fleet";
  project?: string;
  side?: "local" | "remote";
  path?: string;
  profileId: string | null;
  title: string;
  panes?: (string | null)[];
  split?: "row" | "column";
}

const isMainWindow = () => getCurrentWindow().label === "main";

/** Remember the main window's tabs so the next launch can reopen them. */
export function rememberTabs() {
  // Until the startup tabs have been put back (e.g. while locked), there is
  // nothing to save — saving now would erase the list.
  if (!isMainWindow() || !tabsReady || ui.lock.locked) return;
  const saved: SavedTab[] = ui.tabs.map((t) =>
    t.kind === "term"
      ? { kind: "term", profileId: t.profileId, title: t.title, panes: t.panes.map((p) => p.profileId), split: t.split }
      : t.kind === "editor"
        ? { kind: "editor", profileId: t.profileId, title: t.title, side: t.side, path: t.path }
        : t.kind === "fleet"
          ? { kind: "fleet", profileId: null, title: t.title, project: t.project }
          : { kind: t.kind, profileId: t.profileId, title: t.title },
  );
  const active = ui.tabs.findIndex((t) => t.id === ui.activeId);
  localStorage.setItem("lastTabs", JSON.stringify({ tabs: saved, active }));
}

function restoreTabs() {
  let data: { tabs: SavedTab[]; active: number } | null = null;
  try {
    data = JSON.parse(localStorage.getItem("lastTabs") ?? "null");
  } catch {}
  if (!data?.tabs?.length) return;
  for (const saved of data.tabs) {
    const profile = saved.profileId ? profileById(saved.profileId) : null;
    // Skip tabs for connections that have since been deleted.
    if (saved.profileId && !profile) continue;
    if (saved.kind === "editor" && saved.path && saved.side) {
      openEditor({ side: saved.side, path: saved.path, profileId: saved.profileId });
    } else if (saved.kind === "files" && profile) {
      openFiles(profile);
    } else if (saved.kind === "services" && profile) {
      openServices(profile);
    } else if (saved.kind === "server" && profile) {
      openServer(profile);
    } else if (saved.kind === "fleet" && saved.project) {
      openFleet(saved.project);
    } else if (saved.kind === "term") {
      const panes = (saved.panes?.length ? saved.panes : [saved.profileId])
        .filter((id) => !id || profileById(id))
        .slice(0, MAX_PANES)
        .map(newPane);
      if (!panes.length) continue;
      ui.tabs.push({
        id: uid(),
        kind: "term",
        title: profile ? profileLabel(profile) : saved.title,
        profileId: saved.profileId,
        panes,
        split: saved.split ?? "row",
        sizes: panes.map(() => 1 / panes.length),
        focus: panes[0].id,
      });
      if (profile?.forwards.some((f) => f.auto)) api.tunnelStartAuto(profile.id).catch(() => {});
    }
  }
  ui.activeId = ui.tabs[Math.min(Math.max(data.active, 0), ui.tabs.length - 1)]?.id ?? null;
}

// ---- dialogs, toasts, menus -------------------------------------------------

type DialogOptions = Omit<DialogSpec, "id" | "resolve" | "kind" | "icon"> & { icon?: DialogSpec["icon"] };

export function confirmDialog(options: DialogOptions): Promise<boolean> {
  return new Promise((resolve) => {
    ui.dialogs.push({
      icon: options.danger ? "warning" : "question",
      ...options,
      id: uid(),
      kind: "confirm",
      resolve: (v) => resolve(v !== null),
    });
  });
}

/** Like confirmDialog, but with a second way to go ahead (`alt`). */
export function choiceDialog(options: DialogOptions & { alt: string }): Promise<"yes" | "alt" | null> {
  return new Promise((resolve) => {
    ui.dialogs.push({ icon: "question", ...options, id: uid(), kind: "confirm", resolve: (v) => resolve(v as "yes" | "alt" | null) });
  });
}

export function inputDialog(options: DialogOptions): Promise<string | null> {
  return new Promise((resolve) => {
    ui.dialogs.push({ icon: "folder", ...options, id: uid(), kind: "input", resolve });
  });
}

export function settleDialog(id: string, value: string | null) {
  const index = ui.dialogs.findIndex((d) => d.id === id);
  if (index < 0) return;
  const [dialog] = ui.dialogs.splice(index, 1);
  dialog.resolve(value);
}

export function toast(text: unknown, ok = false) {
  const id = uid();
  const message = String(text).replace(/^SESSION_CLOSED:\s*/, "");
  ui.toasts.push({ id, text: message, ok });
  setTimeout(() => {
    ui.toasts = ui.toasts.filter((t) => t.id !== id);
  }, ok ? 3200 : 5200);
}

export function showMenu(event: MouseEvent, items: MenuItem[]) {
  event.preventDefault();
  event.stopPropagation();
  ui.menu = { x: event.clientX, y: event.clientY, items };
}

function showPrompt(req: PromptRequest) {
  if (ui.dialogs.some((d) => d.promptId === req.id)) return;
  const answer = (value: string | null) => api.promptAnswer(req.id, value);
  const base = { id: uid(), promptId: req.id, title: req.title, message: req.message, resolve: answer };
  if (req.kind === "hostkey" || req.kind === "hostkey-changed") {
    const changed = req.kind === "hostkey-changed";
    ui.dialogs.push({
      ...base,
      kind: "confirm",
      icon: changed ? "warning" : "lock",
      detail: req.detail,
      confirm: changed ? "Trust New Key" : "Trust",
      danger: changed,
    });
  } else {
    ui.dialogs.push({
      ...base,
      kind: "input",
      icon: "lock",
      detail: req.detail,
      confirm: "Continue",
      password: true,
      placeholder: req.kind === "passphrase" ? "Passphrase" : "Password",
    });
  }
}

// ---- copying on a server -----------------------------------------------------

/** Copy items on the server itself, shown in its Files tabs while it runs.
 *  Returns false if it was stopped. */
export async function copyOnServer(fsId: string, profileId: string, label: string, items: CopyItem[]): Promise<boolean> {
  const ticket = uid();
  ui.copies.push({ ticket, profileId, label, done: 0, total: items.length, stopping: false });
  try {
    return await api.fsCopy(fsId, ticket, items, (done) => {
      const copy = ui.copies.find((c) => c.ticket === ticket);
      if (copy) copy.done = done;
    });
  } finally {
    ui.copies = ui.copies.filter((c) => c.ticket !== ticket);
    // Files tabs refresh the server side when something on it changes.
    window.dispatchEvent(new CustomEvent("terrust:file-saved", { detail: { side: "remote", profileId } }));
  }
}

// ---- profiles ---------------------------------------------------------------

export async function loadProfiles() {
  [ui.profiles, ui.folders] = await Promise.all([api.profileList(), api.folderList()]);
}

/** Every project path in use, including the parents of nested ones. */
export function allProjects(): string[] {
  const paths = new Set<string>();
  for (const path of [...ui.folders, ...ui.profiles.map((p) => p.group)]) {
    const parts = path.split("/").filter(Boolean);
    parts.forEach((_, i) => paths.add(parts.slice(0, i + 1).join("/")));
  }
  return [...paths].sort((a, b) => a.localeCompare(b));
}

export async function deleteProfile(profile: Profile) {
  const ok = await confirmDialog({
    title: `Delete “${profileLabel(profile)}”?`,
    message: "The connection and its saved password will be removed from this computer.",
    confirm: "Delete",
    danger: true,
  });
  if (!ok) return;
  for (const f of profile.forwards) api.tunnelStop(profile.id, f.id);
  await api.profileDelete(profile.id).catch(toast);
}

export function tunnelFor(profileId: string, forwardId: string): TunnelInfo | undefined {
  return ui.tunnels.find((t) => t.profileId === profileId && t.forwardId === forwardId);
}

// ---- theme ------------------------------------------------------------------

const systemDark = matchMedia("(prefers-color-scheme: dark)");

let lastFrost = 0;

function applyTheme() {
  ui.dark = ui.theme === "system" ? systemDark.matches : ui.theme === "dark";
  ui.look = pickTheme(ui.dark, ui.dark ? ui.settings.darkTheme : ui.settings.lightTheme);
  const root = document.documentElement;
  root.dataset.theme = ui.dark ? "dark" : "light";
  const colors = {
    "--bg-window": ui.look.window,
    "--bg-chrome": ui.look.chrome,
    "--bg-sidebar": ui.look.sidebar,
    "--bg-elevated": ui.look.elevated,
    "--accent": ui.look.accent,
  };
  for (const [name, value] of Object.entries(colors)) root.style.setProperty(name, value);

  const { transparency, blur, blurLevel } = ui.settings;
  const clear = Math.min(MAX_TRANSPARENCY, Math.max(0, transparency));
  root.toggleAttribute("data-glass", clear > 0);
  root.style.setProperty("--solid", `${100 - clear}%`);
  const frost = clear > 0 && blur ? blurLevel / 100 : 0;
  if (frost !== lastFrost) api.windowBlur((lastFrost = frost)).catch(() => {});
  // Native pieces (resize border, system dialogs) follow the app's choice.
  getCurrentWindow().setTheme(ui.theme === "system" ? null : ui.theme).catch(() => {});
}

export function setTheme(theme: ThemeChoice) {
  ui.theme = theme;
  localStorage.setItem("theme", theme);
  applyTheme();
}

export function toggleSidebar() {
  ui.sidebar = !ui.sidebar;
  localStorage.setItem("sidebar", ui.sidebar ? "1" : "0");
}

export function zoom(step: number) {
  const size = step === 0 ? 13 : Math.max(8, Math.min(28, ui.settings.fontSize + step));
  saveSettings({ fontSize: size });
}

// ---- window -----------------------------------------------------------------

export async function requestClose() {
  const unsaved = ui.tabs.filter(isDirty);
  if (unsaved.length) {
    ui.activeId = unsaved[0].id;
    const ok = await confirmDialog({
      title: unsaved.length === 1 ? `“${unsaved[0].title}” has unsaved changes` : `${unsaved.length} files have unsaved changes`,
      message: "Close the window anyway? The changes will be lost.",
      confirm: "Don’t Save",
      danger: true,
    });
    if (!ok) return;
  }
  const verdict = await api.windowCloseRequest().catch(() => "close" as const);
  if (verdict === "hidden") return;
  rememberTabs();
  ui.tabs.forEach(releaseTab);
  await getCurrentWindow().destroy();
}

export async function init() {
  applyTheme();
  systemDark.addEventListener("change", applyTheme);

  const win = getCurrentWindow();
  ui.focused = document.hasFocus();
  window.addEventListener("focus", () => (ui.focused = true));
  window.addEventListener("blur", () => {
    ui.focused = false;
    ui.menu = null;
  });
  win.onCloseRequested((event) => {
    event.preventDefault();
    requestClose();
  });
  // Settings changed in another window.
  window.addEventListener("storage", (e) => {
    if (e.key === "settings") ui.settings = loadSettings();
    else if (e.key === "theme") ui.theme = (e.newValue as ThemeChoice) || "dark";
    else return;
    applyTheme();
  });

  listen("profiles:changed", loadProfiles);
  listen("snippets:changed", loadSnippets);
  listen<TunnelInfo[]>("tunnels", (e) => (ui.tunnels = e.payload));
  listen<Job[]>("transfers", (e) => (ui.jobs = e.payload));
  listen<Job>("transfer:progress", (e) => {
    const index = ui.jobs.findIndex((j) => j.id === e.payload.id);
    if (index >= 0) ui.jobs[index] = e.payload;
  });
  listen<string>("term:exit", (e) => {
    for (const tab of ui.tabs) {
      if (tab.kind !== "term") continue;
      for (const pane of tab.panes) if (pane.sessionId === e.payload) pane.alive = false;
    }
  });
  listen<{ name: string; ok: boolean; error: string | null }>("edit:saved", (e) => {
    if (!document.hasFocus() && getCurrentWindow().label !== "main") return;
    if (e.payload.ok) toast(`Saved “${e.payload.name}” to the server`, true);
    else toast(`Couldn’t save “${e.payload.name}”: ${e.payload.error}`);
  });
  listen<PromptRequest>("prompt", (e) => showPrompt(e.payload));
  listen<string>("prompt:done", (e) => {
    ui.dialogs = ui.dialogs.filter((d) => d.promptId !== e.payload);
  });

  listen<boolean>("lock", (e) => {
    ui.lock.locked = e.payload;
    if (!e.payload) afterUnlock();
  });
  listen<AlertState>("alerts", (e) => (ui.alerts = e.payload));
  ui.lock = await api.lockStatus().catch(() => ({ enabled: false, locked: false }));
  if (ui.lock.locked) {
    // Nothing is loaded until the master password is entered.
    await win.show();
    await win.setFocus();
    return;
  }
  await afterUnlock(true);
  await win.show();
  await win.setFocus();
}

let started = false;
let tabsReady = false;

/** Load everything that needs the app unlocked; on first start, restore tabs too. */
export async function afterUnlock(first = false) {
  if (started && !first) {
    await loadProfiles().catch(() => {});
    return;
  }
  started = true;
  await loadProfiles().catch(toast);
  loadSnippets().catch(() => {});
  api.alertsConfigure(ui.settings.alertMinutes, ui.settings.alertDisk).catch(() => {});
  api.alertsState().then((s) => (ui.alerts = s)).catch(() => {});
  ui.jobs = await api.transferList().catch(() => []);
  ui.tunnels = await api.tunnelList().catch(() => []);
  (await api.promptPending().catch(() => [])).forEach(showPrompt);

  // A tab handed over from another window arrives with its session still running.
  const adopted = (window as any).__TERRUST_ADOPT__ as Tab | null;
  if (adopted) {
    const tab = { ...adopted, id: uid() } as Tab;
    if (tab.kind === "term") {
      for (const pane of tab.panes) {
        if (pane.sessionId) pane.alive = await api.termInfo(pane.sessionId).then((i) => i.alive).catch(() => false);
      }
    }
    ui.tabs.push(tab);
    ui.activeId = tab.id;
  } else if (isMainWindow() && ui.settings.restoreTabs) {
    restoreTabs();
  }
  tabsReady = true;
}

/** Whether a tab is still open in this window (it may close while connecting). */
export function tabOpen(tab: Tab): boolean {
  return ui.tabs.includes(tab);
}
