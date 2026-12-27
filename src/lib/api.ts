import { Channel, invoke } from "@tauri-apps/api/core";

export interface Profile {
  id: string;
  name: string;
  group: string;
  host: string;
  port: number;
  username: string;
  auth: "password" | "key";
  keyPath: string;
  sudo: boolean;
  sudoUser: string;
  /** Another saved connection to hop through; "" for a direct connection. */
  jumpId: string;
  forwards: Forward[];
  watch: boolean;
  bookmarks: string[];
  hasPassword: boolean;
  hasPassphrase: boolean;
}

export interface Forward {
  id: string;
  label: string;
  localPort: number;
  remoteHost: string;
  remotePort: number;
  auto: boolean;
}

export interface TunnelInfo {
  profileId: string;
  forwardId: string;
  localPort: number;
  target: string;
  status: "starting" | "active" | "error";
  error: string | null;
  connections: number;
}

export interface Snippet {
  id: string;
  name: string;
  command: string;
  run: boolean;
}

export interface ImportCandidate {
  key: string;
  source: "winscp" | "putty" | "ssh-config";
  name: string;
  group: string;
  host: string;
  port: number;
  username: string;
  auth: "password" | "key";
  keyPath: string;
  hasPassword: boolean;
  jump: string;
  exists: boolean;
}

export interface Preview {
  kind: "text" | "image" | "binary" | "too-large";
  text: string;
  dataUrl: string;
  size: number;
  truncated: boolean;
}

export interface TextFile {
  text: string;
  mtime: number;
  size: number;
}

export interface Unit {
  name: string;
  description: string;
  load: string;
  active: string;
  sub: string;
  fileState: string;
}

export interface UnitFile {
  path: string;
  text: string;
  savePath: string;
  vendor: boolean;
}

export interface KeyInfo {
  name: string;
  path: string;
  public: string;
  algorithm: string;
  fingerprint: string;
  comment: string;
  encrypted: boolean;
}

export interface Issue {
  profileId: string;
  profileName: string;
  kind: "failed" | "disk" | "unreachable";
  detail: string;
  since: number;
}

export interface AlertState {
  issues: Issue[];
  checked: Record<string, number>;
  intervalMinutes: number;
  diskPercent: number;
}

export interface TreeFile {
  rel: string;
  size: number;
  mtime: number;
}

export interface Ran {
  code: number;
  out: string;
}

export interface ProfileInput extends Omit<Profile, "id" | "hasPassword" | "hasPassphrase" | "bookmarks"> {
  id: string | null;
  /** null leaves the saved secret untouched; "" forgets it. */
  password: string | null;
  passphrase: string | null;
}

export interface Entry {
  name: string;
  path: string;
  isDir: boolean;
  isSymlink: boolean;
  size: number;
  modified: number;
  perms: string;
  mode: number;
  owner: string;
  group: string;
  uid: number | null;
  gid: number | null;
}

export interface Job {
  id: string;
  profileId: string;
  profileName: string;
  direction: "upload" | "download";
  local: string;
  remote: string;
  name: string;
  isDir: boolean;
  status: "queued" | "scanning" | "running" | "paused" | "done" | "error" | "canceled";
  total: number;
  done: number;
  filesTotal: number;
  filesDone: number;
  speed: number;
  error: string | null;
  resumable: boolean;
}

export interface NewJob {
  profileId: string;
  direction: "upload" | "download";
  local: string;
  remote: string;
  isDir: boolean;
}

export interface TermInfo {
  id: string;
  kind: "ssh" | "local";
  profileId: string | null;
  title: string;
  alive: boolean;
}

export interface PromptRequest {
  id: string;
  kind: "hostkey" | "hostkey-changed" | "password" | "passphrase";
  title: string;
  message: string;
  detail: string;
}

export interface LocalInfo {
  home: string;
  downloads: string;
  roots: string[];
  separator: string;
}

/** Something to copy, and the full path its copy gets. */
export interface CopyItem {
  from: string;
  to: string;
}

export const api = {
  profileList: () => invoke<Profile[]>("profile_list"),
  profileSave: (input: ProfileInput) => invoke<Profile>("profile_save", { input }),
  profileDelete: (id: string) => invoke<void>("profile_delete", { id }),
  profileDuplicate: (id: string) => invoke<Profile>("profile_duplicate", { id }),
  profileMove: (id: string, group: string) => invoke<void>("profile_move", { id, group }),
  folderList: () => invoke<string[]>("folder_list"),
  folderCreate: (path: string) => invoke<string>("folder_create", { path }),
  folderRename: (from: string, to: string) => invoke<void>("folder_rename", { from, to }),
  folderDelete: (path: string) => invoke<void>("folder_delete", { path }),

  promptAnswer: (id: string, value: string | null) => invoke<void>("prompt_answer", { id, value }),
  promptPending: () => invoke<PromptRequest[]>("prompt_pending"),

  termOpenSsh: (profileId: string, cols: number, rows: number, initial: string | null = null) =>
    invoke<string>("term_open_ssh", { profileId, cols, rows, initial }),
  termOpenLocal: (cols: number, rows: number) => invoke<string>("term_open_local", { cols, rows }),
  termInfo: (id: string) => invoke<TermInfo>("term_info", { id }),
  termWrite: (id: string, data: string) => invoke<void>("term_write", { id, data }),
  termResize: (id: string, cols: number, rows: number) => invoke<void>("term_resize", { id, cols, rows }),
  termClose: (id: string) => invoke<void>("term_close", { id }),

  fsOpen: (profileId: string, asRoot = false) => invoke<{ id: string; home: string }>("fs_open", { profileId, asRoot }),
  fsDaemonReload: (id: string, profileId: string) => invoke<void>("fs_daemon_reload", { id, profileId }),
  fsAlive: (id: string) => invoke<boolean>("fs_alive", { id }),
  fsClose: (id: string) => invoke<void>("fs_close", { id }),
  fsList: (id: string, path: string) => invoke<Entry[]>("fs_list", { id, path }),
  fsRealpath: (id: string, path: string) => invoke<string>("fs_realpath", { id, path }),
  fsMkdir: (id: string, path: string) => invoke<void>("fs_mkdir", { id, path }),
  fsRename: (id: string, from: string, to: string) => invoke<void>("fs_rename", { id, from, to }),
  /** Copy on the server itself. Resolves to false when stopped with fsCopyCancel. */
  fsCopy: (id: string, ticket: string, items: CopyItem[], onProgress: (done: number) => void) => {
    const progress = new Channel<number>();
    progress.onmessage = onProgress;
    return invoke<boolean>("fs_copy", { id, ticket, items, progress });
  },
  fsCopyCancel: (ticket: string) => invoke<void>("fs_copy_cancel", { ticket }),
  fsDelete: (id: string, paths: string[]) => invoke<void>("fs_delete", { id, paths }),
  fsPreview: (id: string, path: string) => invoke<Preview>("fs_preview", { id, path }),
  fsReadText: (id: string, path: string) => invoke<TextFile>("fs_read_text", { id, path }),
  fsWriteText: (id: string, path: string, text: string, expected: number | null) =>
    invoke<number>("fs_write_text", { id, path, text, expected }),
  fsExists: (id: string, path: string) => invoke<boolean>("fs_exists", { id, path }),
  fsSetAttributes: (id: string, paths: string[], mode: number | null, owner: string | null, group: string | null, recursive: boolean) =>
    invoke<void>("fs_set_attributes", { id, paths, mode, owner, group, recursive }),
  editOpen: (id: string, profileId: string, path: string, editor: string) =>
    invoke<string>("edit_open", { id, profileId, path, editor }),

  localInfo: () => invoke<LocalInfo>("local_info"),
  localList: (path: string) => invoke<Entry[]>("local_list", { path }),
  localMkdir: (path: string) => invoke<void>("local_mkdir", { path }),
  localRename: (from: string, to: string) => invoke<void>("local_rename", { from, to }),
  localCopy: (items: CopyItem[]) => invoke<void>("local_copy", { items }),
  localDelete: (paths: string[]) => invoke<void>("local_delete", { paths }),
  localKinds: (paths: string[]) => invoke<boolean[]>("local_kinds", { paths }),
  localPreview: (path: string) => invoke<Preview>("local_preview", { path }),
  localReadText: (path: string) => invoke<TextFile>("local_read_text", { path }),
  localWriteText: (path: string, text: string, expected: number | null) =>
    invoke<number>("local_write_text", { path, text, expected }),
  localExists: (path: string) => invoke<boolean>("local_exists", { path }),
  localOpen: (path: string) => invoke<void>("local_open", { path }),
  localEdit: (path: string, editor: string) => invoke<void>("local_edit", { path, editor }),
  localReveal: (path: string) => invoke<void>("local_reveal", { path }),

  transferEnqueue: (items: NewJob[]) => invoke<void>("transfer_enqueue", { items }),
  transferList: () => invoke<Job[]>("transfer_list"),
  transferCancel: (id: string) => invoke<void>("transfer_cancel", { id }),
  transferRetry: (id: string) => invoke<void>("transfer_retry", { id }),
  transferPause: (id: string) => invoke<void>("transfer_pause", { id }),
  transferResume: (id: string) => invoke<void>("transfer_resume", { id }),

  tunnelStart: (profileId: string, forwardId: string) => invoke<void>("tunnel_start", { profileId, forwardId }),
  tunnelStartAuto: (profileId: string) => invoke<void>("tunnel_start_auto", { profileId }),
  tunnelStop: (profileId: string, forwardId: string) => invoke<void>("tunnel_stop", { profileId, forwardId }),
  tunnelList: () => invoke<TunnelInfo[]>("tunnel_list"),

  snippetList: () => invoke<Snippet[]>("snippet_list"),
  snippetSave: (snippet: Snippet) => invoke<Snippet>("snippet_save", { snippet }),
  snippetDelete: (id: string) => invoke<void>("snippet_delete", { id }),

  svcOpen: (profileId: string) => invoke<string>("svc_open", { profileId }),
  svcClose: (id: string) => invoke<void>("svc_close", { id }),
  svcList: (id: string) => invoke<Unit[]>("svc_list", { id }),
  svcShow: (id: string, unit: string) => invoke<Record<string, string>>("svc_show", { id, unit }),
  svcAction: (id: string, unit: string | null, action: string) => invoke<string>("svc_action", { id, unit, action }),
  svcReadUnit: (id: string, unit: string) => invoke<UnitFile>("svc_read_unit", { id, unit }),
  svcWriteUnit: (id: string, unit: string, text: string, enable: boolean, start: boolean) =>
    invoke<void>("svc_write_unit", { id, unit, text, enable, start }),
  svcDeleteUnit: (id: string, unit: string) => invoke<void>("svc_delete_unit", { id, unit }),
  svcLogs: (id: string, unit: string, lines: number, since: string) => invoke<string>("svc_logs", { id, unit, lines, since }),
  svcUnfollow: (followId: string) => invoke<void>("svc_unfollow", { followId }),

  svcExec: (id: string, cmd: string, sudo: boolean, input = "") => invoke<Ran>("svc_exec", { id, cmd, sudo, input }),
  svcIsRoot: (id: string) => invoke<boolean>("svc_is_root", { id }),
  hostOpen: (profileId: string) => invoke<string>("svc_open", { profileId, requireSystemd: false }),

  fsRun: (id: string, cwd: string, argv: string[]) => invoke<Ran>("fs_run", { id, cwd, argv }),
  fsSearch: (id: string, dir: string, query: string, content: boolean) => invoke<string[]>("fs_search", { id, dir, query, content }),
  fsTree: (id: string, dir: string) => invoke<TreeFile[]>("fs_tree", { id, dir }),
  localTree: (dir: string) => invoke<TreeFile[]>("local_tree", { dir }),
  localArchive: (dir: string, extract: boolean, archive: string, names: string[]) =>
    invoke<string>("local_archive", { dir, extract, archive, names }),

  termRecordStart: (id: string, path: string) => invoke<void>("term_record_start", { id, path }),
  termRecordStop: (id: string) => invoke<void>("term_record_stop", { id }),

  keysList: () => invoke<KeyInfo[]>("keys_list"),
  keysGenerate: (name: string, comment: string, passphrase: string) => invoke<KeyInfo>("keys_generate", { name, comment, passphrase }),

  profileSetBookmarks: (id: string, bookmarks: string[]) => invoke<void>("profile_set_bookmarks", { id, bookmarks }),
  profileSetWatch: (id: string, watch: boolean) => invoke<void>("profile_set_watch", { id, watch }),
  alertsState: () => invoke<AlertState>("alerts_state"),
  alertsConfigure: (intervalMinutes: number, diskPercent: number) => invoke<void>("alerts_configure", { intervalMinutes, diskPercent }),
  alertsCheckNow: () => invoke<void>("alerts_check_now"),

  lockStatus: () => invoke<{ enabled: boolean; locked: boolean }>("lock_status"),
  lockUnlock: (password: string) => invoke<boolean>("lock_unlock", { password }),
  lockNow: () => invoke<void>("lock_now"),
  lockSet: (current: string, next: string) => invoke<void>("lock_set", { current, new: next }),
  backupExport: (path: string, password: string) => invoke<number>("backup_export", { path, password }),
  backupImport: (path: string, password: string) =>
    invoke<{ added: number; updated: number; snippets: number }>("backup_import", { path, password }),

  importScan: () => invoke<ImportCandidate[]>("import_scan"),
  importApply: (keys: string[], project: string) => invoke<number>("import_apply", { keys, project }),
  transferRemove: (id: string) => invoke<void>("transfer_remove", { id }),
  transferClear: () => invoke<void>("transfer_clear"),

  windowNew: (adopt: unknown = null) => invoke<void>("window_new", { adopt }),
  /** Blur what is behind a see-through window: 0 (off) to 1 (fully frosted). */
  windowBlur: (strength: number) => invoke<void>("window_blur", { strength }),
  windowCloseRequest: () => invoke<"hidden" | "close">("window_close_request"),
};

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = n / 1024;
  let i = 0;
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024;
    i++;
  }
  return `${value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${units[i]}`;
}

export function formatDate(seconds: number): string {
  if (!seconds) return "—";
  const d = new Date(seconds * 1000);
  const now = new Date();
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (d.toDateString() === now.toDateString()) return `Today, ${time}`;
  const sameYear = d.getFullYear() === now.getFullYear();
  return d.toLocaleDateString([], { day: "numeric", month: "short", year: sameYear ? undefined : "numeric" }) +
    (sameYear ? `, ${time}` : "");
}

export function formatDuration(seconds: number): string {
  if (!isFinite(seconds) || seconds < 0) return "";
  if (seconds < 60) return `${Math.ceil(seconds)}s left`;
  if (seconds < 3600) return `${Math.ceil(seconds / 60)} min left`;
  return `${Math.floor(seconds / 3600)}h ${Math.ceil((seconds % 3600) / 60)}m left`;
}
