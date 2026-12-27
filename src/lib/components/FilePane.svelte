<script lang="ts">
  import { open as pickFolder } from "@tauri-apps/plugin-dialog";
  import { tick, untrack } from "svelte";
  import { api, formatBytes, formatDate, type Entry } from "../api";
  import { choiceDialog, confirmDialog, copyOnServer, inputDialog, openEditor, showMenu, toast, ui, type MenuItem } from "../state.svelte";
  import Icon from "./Icon.svelte";

  type Side = "local" | "remote";

  let {
    side,
    title,
    fsId = null,
    profileId = null,
    asRoot = false,
    onLost,
    start,
    separator = "/",
    path = $bindable(""),
    entries = $bindable([]),
    onTransfer,
    onPasteAcross,
    bookmarks = [],
    onToggleBookmark,
    onSearch,
    onCompareFolders,
    onCompareWithOther,
  }: {
    side: Side;
    title: string;
    fsId?: string | null;
    profileId?: string | null;
    /** The server session runs as root. */
    asRoot?: boolean;
    /** The connection dropped; reconnect, then the action is tried again. */
    onLost?: () => Promise<void>;
    start: string;
    separator?: string;
    path?: string;
    entries?: Entry[];
    /** Send these items to the other pane (optionally into one of its folders). */
    onTransfer: (items: Entry[], intoDir?: string) => void;
    /** Paste items copied in the other pane: a transfer into this one. */
    onPasteAcross: (items: Entry[], intoDir: string) => void;
    /** Saved folders (server side). */
    bookmarks?: string[];
    onToggleBookmark?: (path: string) => void;
    onSearch?: (dir: string) => void;
    onCompareFolders?: () => void;
    /** Compare a file with the file of the same name in the other pane's folder. */
    onCompareWithOther?: (entry: Entry) => void;
  } = $props();

  const windowsPaths = $derived(side === "local" && separator === "\\");
  const sendLabel = $derived(side === "local" ? "Upload" : "Download");

  let loading = $state(false);
  let error = $state("");
  let selection = $state<string[]>([]);
  let anchor = $state<string | null>(null);
  let sortKey = $state<"name" | "size" | "modified">("name");
  let ascending = $state(true);
  let back = $state<string[]>([]);
  let forward = $state<string[]>([]);
  let editingPath = $state(false);
  let pathDraft = $state("");
  let hover = $state(false);
  let listEl: HTMLDivElement;

  const sorted = $derived.by(() => {
    const dir = ascending ? 1 : -1;
    return [...entries].sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
      if (sortKey === "size" && a.size !== b.size) return (a.size - b.size) * dir;
      if (sortKey === "modified" && a.modified !== b.modified) return (a.modified - b.modified) * dir;
      return a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: "base" }) * dir;
    });
  });
  const selected = $derived(sorted.filter((e) => selection.includes(e.path)));
  const dropTarget = $derived(!!ui.drag && ui.drag.side !== side && hover);

  // ---- paths ----------------------------------------------------------------

  function join(dir: string, name: string) {
    return dir.endsWith(separator) ? dir + name : dir + separator + name;
  }

  function parentOf(p: string): string {
    if (!windowsPaths) {
      const trimmed = p.replace(/\/+$/, "");
      const cut = trimmed.lastIndexOf("/");
      return cut <= 0 ? "/" : trimmed.slice(0, cut);
    }
    // On Windows the level above a drive is the list of drives, shown as "".
    if (p === "" || /^[A-Za-z]:\\?$/.test(p)) return "";
    const trimmed = p.replace(/\\+$/, "");
    const parent = trimmed.slice(0, trimmed.lastIndexOf("\\"));
    return /^[A-Za-z]:$/.test(parent) ? parent + "\\" : parent;
  }

  const crumbs = $derived.by(() => {
    const out: { label: string; path: string }[] = [];
    if (windowsPaths) {
      out.push({ label: "This PC", path: "" });
      let acc = "";
      for (const part of path.split("\\").filter(Boolean)) {
        acc = acc ? join(acc, part) : part + "\\";
        out.push({ label: part, path: acc });
      }
    } else {
      out.push({ label: "/", path: "/" });
      let acc = "";
      for (const part of path.split("/").filter(Boolean)) {
        acc += "/" + part;
        out.push({ label: part, path: acc });
      }
    }
    return out;
  });
  // A path too long for the bar keeps its end (where you are) in view.
  let crumbsEl = $state<HTMLDivElement>();
  $effect(() => {
    crumbs;
    if (crumbsEl) crumbsEl.scrollLeft = crumbsEl.scrollWidth;
  });
  const atTop = $derived(windowsPaths ? path === "" : path === "/");

  // ---- loading --------------------------------------------------------------

  let ticket = 0;

  /** Run a server operation; if the connection had dropped, reconnect and try once more. */
  async function remote<T>(work: () => Promise<T>): Promise<T> {
    try {
      return await work();
    } catch (e) {
      if (!onLost || !String(e).startsWith("SESSION_CLOSED")) throw e;
      await onLost();
      return await work();
    }
  }

  async function list(target: string): Promise<Entry[]> {
    if (side === "remote") return remote(() => api.fsList(fsId!, target));
    if (target === "" && windowsPaths) {
      const { roots } = await api.localInfo();
      return roots.map((r) => ({
        name: r, path: r, isDir: true, isSymlink: false, size: 0, modified: 0, perms: "",
        mode: 0, owner: "", group: "", uid: null, gid: null,
      }));
    }
    return api.localList(target);
  }

  async function go(target: string, record = true) {
    const mine = ++ticket;
    loading = true;
    try {
      const result = await list(target);
      if (mine !== ticket) return;
      if (record && target !== path) {
        back.push(path);
        forward = [];
      }
      const keep = target === path ? selection : [];
      const focused = !!listEl?.contains(document.activeElement);
      loaded = true;
      path = target;
      entries = result;
      selection = keep.filter((p) => result.some((e) => e.path === p));
      error = "";
      // The focused row may be gone now; without this the keyboard would stop
      // working in the folder that was just opened.
      await tick();
      if (focused && document.activeElement === document.body) listEl?.focus({ preventScroll: true });
    } catch (e) {
      if (mine === ticket) error = String(e).replace(/^SESSION_CLOSED:\s*/, "");
    } finally {
      if (mine === ticket) loading = false;
    }
  }

  let loaded = false;

  /** Open the folder holding `target` and select it. */
  export async function reveal(target: string) {
    await go(parentOf(target));
    selection = [target];
    anchor = target;
    listEl?.querySelector<HTMLElement>(`[data-path="${CSS.escape(target)}"]`)?.scrollIntoView({ block: "center" });
  }

  // ---- archives ----

  const ARCHIVE = /\.(tar\.gz|tgz|tar\.xz|txz|tar\.bz2|tbz2|tar|zip)$/i;

  async function compress(items: Entry[]) {
    const base = items.length === 1 ? items[0].name : "archive";
    const name = (await inputDialog({
      title: items.length === 1 ? `Compress “${items[0].name}”` : `Compress ${items.length} items`,
      message: side === "local" ? "The format follows the name: .zip, .tar.gz, …" : "The format follows the name: .tar.gz, .tar.xz, .zip (needs zip on the server)",
      value: `${base}${side === "local" ? ".zip" : ".tar.gz"}`,
      confirm: "Compress",
      icon: "folder",
    }))?.trim();
    if (!name) return;
    const names = items.map((i) => i.name);
    loading = true;
    try {
      if (side === "local") {
        await api.localArchive(path, false, name, names);
      } else {
        const argv = /\.zip$/i.test(name)
          ? ["zip", "-qr", name, "--", ...names]
          : ["tar", /\.xz$/i.test(name) ? "-cJf" : /\.bz2$/i.test(name) ? "-cjf" : /\.tar$/i.test(name) ? "-cf" : "-czf", name, "--", ...names];
        const r = await remote(() => api.fsRun(fsId!, path, argv));
        if (r.code !== 0) throw new Error(r.out || "Compressing failed");
      }
      toast(`Created ${name}`, true);
    } catch (e) {
      toast(e);
    }
    await refresh();
    selection = [join(path, name)];
  }

  async function extract(entry: Entry) {
    loading = true;
    try {
      if (side === "local") {
        await api.localArchive(path, true, entry.name, []);
      } else {
        const argv = /\.zip$/i.test(entry.name) ? ["unzip", "-o", "-q", "--", entry.name] : ["tar", "-xf", entry.name];
        const r = await remote(() => api.fsRun(fsId!, path, argv));
        if (r.code !== 0) throw new Error(r.out || "Extracting failed");
      }
      toast(`Extracted ${entry.name}`, true);
    } catch (e) {
      toast(e);
    }
    await refresh();
  }

  /** Reload the current folder. Does nothing until the first folder has loaded,
   *  so an early refresh can't override where the pane was asked to start. */
  export function refresh() {
    return loaded ? go(path, false) : Promise.resolve();
  }

  function goBack() {
    const target = back.pop();
    if (target === undefined) return;
    forward.push(path);
    go(target, false);
  }

  function goForward() {
    const target = forward.pop();
    if (target === undefined) return;
    back.push(path);
    go(target, false);
  }

  $effect(() => {
    const first = start;
    untrack(() => go(first, false));
  });

  function commitPath() {
    editingPath = false;
    const target = pathDraft.trim();
    if (target && target !== path) go(target);
  }

  // ---- selection ------------------------------------------------------------

  function select(e: MouseEvent, entry: Entry) {
    if (e.shiftKey && anchor) {
      const a = sorted.findIndex((x) => x.path === anchor);
      const b = sorted.findIndex((x) => x.path === entry.path);
      selection = sorted.slice(Math.min(a, b), Math.max(a, b) + 1).map((x) => x.path);
      return;
    }
    if (e.ctrlKey || e.metaKey) {
      selection = selection.includes(entry.path)
        ? selection.filter((p) => p !== entry.path)
        : [...selection, entry.path];
    } else {
      selection = [entry.path];
    }
    anchor = entry.path;
  }

  const IMAGE = /\.(png|jpe?g|gif|webp|bmp|ico|svg)$/i;

  /** Double-click / Enter: folders open, images get Quick Look, other files open in the editor. */
  function open(entry: Entry) {
    if (entry.isDir) go(entry.path);
    else if (IMAGE.test(entry.name)) preview(entry);
    else edit(entry);
  }

  function moveSelection(step: number, extend: boolean) {
    if (!sorted.length) return;
    const current = sorted.findIndex((e) => e.path === (selection.at(-1) ?? ""));
    const next = sorted[Math.max(0, Math.min(sorted.length - 1, current + step))];
    if (extend && anchor) {
      const a = sorted.findIndex((x) => x.path === anchor);
      const b = sorted.indexOf(next);
      selection = sorted.slice(Math.min(a, b), Math.max(a, b) + 1).map((x) => x.path);
      // Keep the moving end last so the next arrow key continues from it.
      selection = [...selection.filter((p) => p !== next.path), next.path];
    } else {
      selection = [next.path];
      anchor = next.path;
    }
    listEl.querySelector<HTMLElement>(`[data-path="${CSS.escape(next.path)}"]`)?.scrollIntoView({ block: "nearest" });
  }

  // ---- actions --------------------------------------------------------------

  async function newFolder() {
    if (windowsPaths && path === "") return;
    const name = await inputDialog({ title: "New Folder", message: `Create a folder in ${path}`, value: "untitled folder", confirm: "Create" });
    if (!name?.trim()) return;
    try {
      const target = join(path, name.trim());
      await (side === "remote" ? remote(() => api.fsMkdir(fsId!, target)) : api.localMkdir(target));
      await refresh();
      selection = [target];
    } catch (e) {
      toast(e);
    }
  }

  // ---- rename in place, move, cut & paste -------------------------------------

  let renaming = $state<string | null>(null);
  let renameDraft = $state("");

  /** Edit the name right in its row, as in Finder and Explorer. */
  function rename(entry: Entry) {
    renaming = entry.path;
    renameDraft = entry.name;
  }

  function focusRename(input: HTMLInputElement) {
    input.focus();
    // Select the name without its extension, so typing keeps ".conf" etc.
    const dot = input.value.lastIndexOf(".");
    input.setSelectionRange(0, dot > 0 ? dot : input.value.length);
  }

  async function exists(target: string) {
    return side === "remote" ? remote(() => api.fsExists(fsId!, target)) : api.localExists(target);
  }

  async function move(from: string, to: string) {
    await (side === "remote" ? remote(() => api.fsRename(fsId!, from, to)) : api.localRename(from, to));
  }

  async function commitRename() {
    const entry = sorted.find((e) => e.path === renaming);
    const name = renameDraft.trim();
    renaming = null;
    listEl?.focus();
    if (!entry || !name || name === entry.name) return;
    if (name.includes("/") || (windowsPaths && /[\\/:*?"<>|]/.test(name))) {
      toast("A name can’t contain / or other reserved characters.");
      return;
    }
    const target = join(path, name);
    try {
      // Changing only the letter case is a real rename even where names ignore case.
      if (name.toLowerCase() !== entry.name.toLowerCase() && (await exists(target))) {
        toast(`“${name}” already exists in this folder.`);
        return;
      }
      await move(entry.path, target);
      await refresh();
      selection = [target];
    } catch (e) {
      toast(e);
    }
  }

  function onRenameKey(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === "Enter") commitRename();
    else if (e.key === "Escape") {
      renaming = null;
      listEl?.focus();
    }
  }

  function sameOrInside(target: string, item: Entry) {
    const fold = (s: string) => (windowsPaths ? s.toLowerCase() : s);
    const t = fold(target);
    const p = fold(item.path);
    return t === p || t.startsWith(p.endsWith(separator) ? p : p + separator);
  }

  /** Move items into another folder on this same side. */
  async function moveInto(items: Entry[], dir: string) {
    const moving = items.filter((i) => !sameOrInside(dir, i) && parentOf(i.path) !== dir);
    if (!moving.length) return;
    let moved = 0;
    for (const item of moving) {
      const target = join(dir, item.name);
      try {
        if (await exists(target)) {
          toast(`“${item.name}” already exists in ${dir} — not moved.`);
          continue;
        }
        await move(item.path, target);
        moved++;
      } catch (e) {
        toast(e);
      }
    }
    if (ui.clip?.side === side) ui.clip = null;
    await refresh();
    if (moved) toast(`Moved ${moved === 1 ? `“${moving[0].name}”` : `${moved} items`} to ${dir}`, true);
  }

  async function moveDialog(items: Entry[]) {
    const dir = await inputDialog({
      title: items.length === 1 ? `Move “${items[0].name}”` : `Move ${items.length} items`,
      message: "Type the folder to move into.",
      value: path,
      confirm: "Move",
      icon: "folder",
    });
    if (dir?.trim()) moveInto(items, dir.trim());
  }

  // ---- copy, cut and paste ----

  /** What a paste here would use: items from this same place, or — copied
   *  rather than cut — from the other pane, which makes it a transfer. */
  const clipHere = $derived.by(() => {
    const clip = ui.clip;
    if (!clip) return null;
    if (clip.side !== side) return clip.mode === "copy" && (side === "remote" || clip.profileId === profileId) ? clip : null;
    return side === "local" || clip.profileId === profileId ? clip : null;
  });

  function hold(mode: "copy" | "cut", items: Entry[]) {
    if (!items.length || (windowsPaths && path === "")) return;
    ui.clip = { mode, side, profileId, entries: items };
  }

  function paste(into = path) {
    if (windowsPaths && into === "") return;
    if (!clipHere) {
      if (ui.clip) toast(ui.clip.mode === "cut" ? "Items that were cut can only be moved within the same computer." : "Those items are on another server. Download them first, then upload them here.");
      return;
    }
    if (clipHere.side !== side) onPasteAcross(clipHere.entries, into);
    else if (clipHere.mode === "cut") moveInto(clipHere.entries, into);
    else copyInto(clipHere.entries, into);
  }

  /** "report.txt" → "report copy.txt", "report copy 2.txt", … */
  function copyName(item: Entry, attempt: number) {
    const dot = item.isDir ? -1 : item.name.search(/(\.tar)?\.[^.]+$/i);
    const stem = dot > 0 ? item.name.slice(0, dot) : item.name;
    return `${stem} copy${attempt > 1 ? ` ${attempt}` : ""}${dot > 0 ? item.name.slice(dot) : ""}`;
  }

  async function freeTarget(item: Entry, dir: string, used: Set<string>) {
    for (let attempt = 1; ; attempt++) {
      const target = join(dir, copyName(item, attempt));
      if (!used.has(target) && !(await exists(target))) return target;
    }
  }

  /** Copy items into a folder on this same side; on a server, the server does the copying. */
  async function copyInto(items: Entry[], dir: string) {
    const copying = items.filter((i) => {
      if (!i.isDir || !sameOrInside(dir, i)) return true;
      toast(`“${i.name}” can’t be copied into itself.`);
      return false;
    });
    if (!copying.length) return;
    try {
      // Pasting next to the original always makes a second copy.
      const beside = (i: Entry) => parentOf(i.path) === dir;
      const taken = new Set<string>();
      for (const i of copying) if (!beside(i) && (await exists(join(dir, i.name)))) taken.add(i.path);
      let keepBoth = false;
      if (taken.size) {
        const first = copying.find((i) => taken.has(i.path))!;
        const answer = await choiceDialog({
          title: taken.size === 1 ? `“${first.name}” already exists` : `${taken.size} items already exist`,
          message: `${dir} already has ${taken.size === 1 ? "an item with this name" : "items with these names"}. Replacing overwrites files; folders are merged.`,
          alt: "Keep Both",
          confirm: "Replace",
          danger: true,
        });
        if (!answer) return;
        keepBoth = answer === "alt";
      }
      const used = new Set<string>();
      const jobs = [];
      for (const i of copying) {
        const to = beside(i) || (keepBoth && taken.has(i.path)) ? await freeTarget(i, dir, used) : join(dir, i.name);
        used.add(to);
        jobs.push({ from: i.path, to });
      }
      const what = copying.length === 1 ? `“${copying[0].name}”` : `${copying.length} items`;
      if (side === "remote") {
        // Asking what exists has just used the connection, so it is alive.
        if (!(await copyOnServer(fsId!, profileId!, what, jobs))) return;
      } else {
        loading = true;
        await api.localCopy(jobs);
      }
      toast(`Copied ${what} to ${dir}`, true);
      await refresh();
      if (dir === path) selection = jobs.map((j) => j.to);
    } catch (e) {
      toast(e);
      await refresh();
    }
  }

  const copies = $derived(side === "remote" ? ui.copies.filter((c) => c.profileId === profileId) : []);

  function stopCopy(ticket: string) {
    const copy = ui.copies.find((c) => c.ticket === ticket);
    if (copy) copy.stopping = true;
    api.fsCopyCancel(ticket).catch(toast);
  }

  async function remove(items: Entry[]) {
    if (!items.length) return;
    const what = items.length === 1 ? `“${items[0].name}”` : `${items.length} items`;
    const ok = await confirmDialog({
      title: `Delete ${what}?`,
      message: `${items.some((i) => i.isDir) ? "Folders are deleted with everything inside them. " : ""}This can’t be undone.`,
      confirm: "Delete",
      danger: true,
    });
    if (!ok) return;
    loading = true;
    try {
      const paths = items.map((i) => i.path);
      await (side === "remote" ? remote(() => api.fsDelete(fsId!, paths)) : api.localDelete(paths));
    } catch (e) {
      toast(e);
    }
    await refresh();
  }

  function preview(entry: Entry) {
    if (entry.isDir) return;
    ui.preview = { side, entry, fsId, profileId };
  }

  function edit(entry: Entry) {
    openEditor({ side, path: entry.path, profileId: side === "remote" ? profileId : null, fsId, asRoot: side === "remote" && asRoot });
  }

  async function newFile() {
    if (windowsPaths && path === "") return;
    const name = (await inputDialog({ title: "New File", message: `Create a file in ${path}`, value: "untitled.txt", confirm: "Create", icon: "question" }))?.trim();
    if (!name) return;
    const target = join(path, name);
    try {
      const exists = side === "remote" ? await remote(() => api.fsExists(fsId!, target)) : await api.localExists(target);
      if (exists) {
        toast(`“${name}” already exists here.`);
        return;
      }
      await (side === "remote" ? remote(() => api.fsWriteText(fsId!, target, "", null)) : api.localWriteText(target, "", null));
      await refresh();
      selection = [target];
      openEditor({ side, path: target, profileId: side === "remote" ? profileId : null, fsId });
    } catch (e) {
      toast(e);
    }
  }

  async function editExternal(entry: Entry) {
    try {
      if (side === "remote") await remote(() => api.editOpen(fsId!, profileId!, entry.path, ui.settings.editor));
      else await api.localEdit(entry.path, ui.settings.editor);
    } catch (e) {
      toast(e);
    }
  }

  function permissions(items: Entry[]) {
    if (side !== "remote" || !fsId) return;
    ui.perms = { fsId, entries: items, done: refresh };
  }

  /** Jump to a folder chosen in the system folder picker. */
  async function chooseFolder() {
    const picked = await pickFolder({ directory: true, multiple: false, defaultPath: path || undefined, title: "Open Folder" });
    if (typeof picked === "string") go(picked);
  }

  function onKeydown(e: KeyboardEvent) {
    if ((e.target as HTMLElement).tagName === "INPUT") return;
    // With Caps Lock on, Ctrl+C arrives as "C".
    switch (e.key.length === 1 ? e.key.toLowerCase() : e.key) {
      case "ArrowDown": moveSelection(1, e.shiftKey); break;
      case "ArrowUp": moveSelection(-1, e.shiftKey); break;
      case "Enter": if (selected.length === 1) open(selected[0]); else if (selected.length) onTransfer(selected); break;
      case "Backspace": if (!atTop) go(parentOf(path)); break;
      case "Delete": remove(selected); break;
      case "F2": if (selected.length === 1) rename(selected[0]); break;
      case "c": if (!e.ctrlKey || !selected.length || getSelection()?.toString()) return; hold("copy", selected); break;
      case "x": if (!e.ctrlKey) return; hold("cut", selected); break;
      case "v": if (!e.ctrlKey) return; paste(); break;
      case "F4": if (selected.length === 1 && !selected[0].isDir) edit(selected[0]); break;
      case "F5": refresh(); break;
      case " ": if (selected.length === 1) preview(selected[0]); else return; break;
      case "a": if (!e.ctrlKey) return; selection = sorted.map((x) => x.path); break;
      default: return;
    }
    e.preventDefault();
  }

  function rowMenu(e: MouseEvent, entry: Entry | null) {
    if (entry && !selection.includes(entry.path)) {
      selection = [entry.path];
      anchor = entry.path;
    }
    if (!entry) selection = [];
    const items = entry ? sorted.filter((x) => selection.includes(x.path)) : [];
    const one = items.length === 1 ? items[0] : null;
    const menu: MenuItem[] = [];
    if (items.length) {
      menu.push({ label: `${sendLabel}${items.length > 1 ? ` ${items.length} Items` : ""}`, icon: side === "local" ? "arrow-up" : "arrow-down", action: () => onTransfer(items) });
      if (one?.isDir) menu.push({ label: "Open", icon: "folder", action: () => go(one.path) });
      if (one && !one.isDir) {
        menu.push({ label: "Quick Look", icon: "eye", hint: "Space", action: () => preview(one) });
        menu.push({ label: "Edit", icon: "edit", hint: "F4", action: () => edit(one) });
        menu.push({ label: "Edit in External Editor", action: () => editExternal(one) });
        if (side === "local") menu.push({ label: "Open with Default App", icon: "open-external", action: () => api.localOpen(one.path).catch(toast) });
      }
      if (one && side === "local") menu.push({ label: "Show in Explorer", icon: "folder", action: () => api.localReveal(one.path).catch(toast) });
      if (one && !one.isDir && onCompareWithOther) menu.push({ label: "Compare with Same Name on Other Side", icon: "compare", action: () => onCompareWithOther!(one) });
      if (items.length === 2 && items.every((i) => !i.isDir))
        menu.push({
          label: "Compare These Two Files",
          icon: "compare",
          action: () => (ui.diff = {
            left: { side, path: items[0].path, fsId, label: items[0].name },
            right: { side, path: items[1].path, fsId, label: items[1].name },
          }),
        });
      menu.push({ separator: true });
      menu.push({ label: "Compress…", icon: "archive", action: () => compress(items) });
      if (one && !one.isDir && ARCHIVE.test(one.name)) menu.push({ label: "Extract Here", icon: "archive", action: () => extract(one) });
      menu.push({ separator: true });
      if (one) menu.push({ label: "Rename", hint: "F2", action: () => rename(one) });
      menu.push({ label: "Copy", icon: "copy", hint: "Ctrl+C", action: () => hold("copy", items) });
      menu.push({ label: "Cut", hint: "Ctrl+X", action: () => hold("cut", items) });
      menu.push({ label: "Move to…", action: () => moveDialog(items) });
      if (one?.isDir && clipHere) menu.push({ label: `Paste into “${one.name}”`, hint: "", action: () => paste(one.path) });
      if (side === "remote") menu.push({ label: "Permissions…", icon: "lock", action: () => permissions(items) });
      if (one) menu.push({ label: "Copy Path", action: () => navigator.clipboard.writeText(one.path) });
      menu.push({ label: "Delete…", icon: "trash", hint: "Del", danger: true, action: () => remove(items) });
      menu.push({ separator: true });
    }
    menu.push({ label: "New Folder…", icon: "folder-plus", disabled: windowsPaths && path === "", action: newFolder });
    menu.push({ label: "New File…", icon: "file", disabled: windowsPaths && path === "", action: newFile });
    if (clipHere && !(windowsPaths && path === ""))
      menu.push({ label: `Paste ${clipHere.entries.length === 1 ? `“${clipHere.entries[0].name}”` : `${clipHere.entries.length} Items`} Here`, hint: "Ctrl+V", action: () => paste() });
    menu.push({ label: "Refresh", icon: "refresh", hint: "F5", action: refresh });
    if (side === "local" && path) menu.push({ label: "Show in Explorer", icon: "open-external", action: () => api.localReveal(path).catch(toast) });
    showMenu(e, menu);
  }

  // ---- dragging to the other pane -------------------------------------------
  // Done with pointer events: native HTML drag-and-drop is switched off in the
  // webview so that files can be dropped in from the desktop.

  function onRowPointerDown(e: PointerEvent, entry: Entry) {
    if (e.button !== 0 || (windowsPaths && path === "") || (e.target as HTMLElement).closest("input")) return;
    const startX = e.clientX;
    const startY = e.clientY;
    let dragging = false;

    const move = (ev: PointerEvent) => {
      if (!dragging) {
        if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 6) return;
        dragging = true;
        if (!selection.includes(entry.path)) {
          selection = [entry.path];
          anchor = entry.path;
        }
        ui.drag = { side, entries: sorted.filter((x) => selection.includes(x.path)), x: ev.clientX, y: ev.clientY };
      } else if (ui.drag) {
        ui.drag.x = ev.clientX;
        ui.drag.y = ev.clientY;
      }
    };
    const up = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      const drag = ui.drag;
      ui.drag = null;
      if (!dragging || !drag) return;
      const under = document.elementFromPoint(ev.clientX, ev.clientY);
      const pane = under?.closest<HTMLElement>("[data-pane]");
      if (!pane) return;
      const folder = under?.closest<HTMLElement>("[data-dir]");
      if (pane.dataset.pane === side) {
        // Dropped on a folder in the same pane: move it there.
        if (folder?.dataset.dir !== undefined) moveInto(drag.entries, folder.dataset.dir);
        return;
      }
      onTransfer(drag.entries, folder?.dataset.dir);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

  function sortBy(key: typeof sortKey) {
    if (sortKey === key) ascending = !ascending;
    else {
      sortKey = key;
      ascending = key === "name";
    }
  }

  const summary = $derived.by(() => {
    if (selected.length) {
      const bytes = selected.reduce((sum, e) => sum + e.size, 0);
      const files = selected.some((e) => !e.isDir);
      return `${selected.length} of ${entries.length} selected${files ? ` · ${formatBytes(bytes)}` : ""}`;
    }
    return `${entries.length} ${entries.length === 1 ? "item" : "items"}`;
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="pane"
  class:drop={dropTarget}
  data-pane={side}
  onpointerenter={() => (hover = true)}
  onpointerleave={() => (hover = false)}
  onkeydown={onKeydown}
>
  <div class="bar">
    <span class="side">{title}</span>
    <button class="icon-btn" aria-label="Back" title="Back" disabled={!back.length} onclick={goBack}><Icon name="chevron-left" /></button>
    <button class="icon-btn" aria-label="Forward" title="Forward" disabled={!forward.length} onclick={goForward}><Icon name="chevron-right" /></button>
    <button class="icon-btn" aria-label="Enclosing folder" title="Enclosing folder" disabled={atTop} onclick={() => go(parentOf(path))}><Icon name="arrow-up" /></button>
    <div class="grow"></div>
    {#if side === "local"}
      <button class="icon-btn" aria-label="Open folder" title="Open Folder… — choose a folder in the Windows picker" onclick={chooseFolder}><Icon name="folder" /></button>
      <button class="icon-btn" aria-label="Show in Explorer" title="Show this folder in Explorer" disabled={!path} onclick={() => api.localReveal(path).catch(toast)}><Icon name="open-external" /></button>
    {/if}
    {#if onToggleBookmark}
      <button class="icon-btn" class:starred={bookmarks.includes(path)} aria-label="Bookmark this folder" title={bookmarks.includes(path) ? "Remove bookmark" : "Bookmark this folder"} onclick={() => onToggleBookmark!(path)}><Icon name="star" /></button>
      <button class="icon-btn" aria-label="Bookmarks" title="Bookmarked folders" disabled={!bookmarks.length} onclick={(e) => showMenu(e, bookmarks.map((b) => ({ label: b, icon: "folder", action: () => go(b) })))}><Icon name="chevron-down" /></button>
    {/if}
    {#if onSearch}
      <button class="icon-btn" aria-label="Find files" title="Find files in this folder" onclick={() => onSearch!(path)}><Icon name="search" /></button>
    {/if}
    {#if onCompareFolders}
      <button class="icon-btn" aria-label="Compare folders" title="Compare with the folder open on the other side" onclick={onCompareFolders}><Icon name="compare" /></button>
    {/if}
    <button class="icon-btn" aria-label="New folder" title="New folder" disabled={windowsPaths && path === ""} onclick={newFolder}><Icon name="folder-plus" /></button>
    <button class="icon-btn" class:spin={loading} aria-label="Refresh" title="Refresh (F5)" onclick={refresh}><Icon name="refresh" /></button>
    <button class="send" disabled={!selected.length} onclick={() => onTransfer(selected)}>
      <Icon name={side === "local" ? "arrow-up" : "arrow-down"} size={13} />{sendLabel}
    </button>
  </div>

  <div class="pathbar">
    {#if editingPath}
      <!-- svelte-ignore a11y_autofocus -->
      <input class="field mono" bind:value={pathDraft} autofocus spellcheck="false"
        onblur={commitPath}
        onkeydown={(e) => { if (e.key === "Enter") commitPath(); if (e.key === "Escape") { editingPath = false; e.stopPropagation(); } }} />
    {:else}
      <div class="crumbs" bind:this={crumbsEl} role="button" tabindex="-1" title="Click to type a path"
        onclick={() => { pathDraft = path; editingPath = true; }} onkeydown={() => {}}>
        {#each crumbs as crumb, i (crumb.path)}
          {#if i > 0}<span class="sep"><Icon name="chevron-right" size={9} /></span>{/if}
          <button class="crumb" class:last={i === crumbs.length - 1} onclick={(e) => { e.stopPropagation(); go(crumb.path); }}>{crumb.label}</button>
        {/each}
      </div>
    {/if}
  </div>

  {#if error}
    <div class="error"><Icon name="warning" size={14} /><span>{error}</span>
      <button class="btn quiet" onclick={() => (error = "")}>Dismiss</button></div>
  {/if}

  <div class="head">
    <button class="col name" onclick={() => sortBy("name")}>Name{#if sortKey === "name"}<span class="arrow" class:desc={!ascending}><Icon name="chevron-down" size={9} /></span>{/if}</button>
    <button class="col size" onclick={() => sortBy("size")}>Size{#if sortKey === "size"}<span class="arrow" class:desc={!ascending}><Icon name="chevron-down" size={9} /></span>{/if}</button>
    <button class="col date" onclick={() => sortBy("modified")}>Date Modified{#if sortKey === "modified"}<span class="arrow" class:desc={!ascending}><Icon name="chevron-down" size={9} /></span>{/if}</button>
    {#if side === "remote"}<span class="col perms">Permissions</span>{/if}
  </div>

  <!-- Keyboard handling for the list and its rows lives on the pane (onKeydown). -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_click_events_have_key_events -->
  <div class="list" class:busy={loading} class:dragging={!!ui.drag} bind:this={listEl} tabindex="0" role="listbox" aria-multiselectable="true" aria-label="{title} files"
    onclick={(e) => { if (e.target === listEl) selection = []; }}
    oncontextmenu={(e) => { if (e.target === listEl) rowMenu(e, null); }}>
    {#if !atTop}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div class="row parent" role="option" tabindex="-1" aria-selected="false" title="Go to the enclosing folder (Backspace)"
        data-dir={parentOf(path)} onclick={() => (selection = [])} ondblclick={() => go(parentOf(path))}>
        <span class="col name">
          <span class="glyph folder"><Icon name="folder" size={15} /></span>
          <span class="label">..</span>
        </span>
      </div>
    {/if}
    {#each sorted as entry (entry.path)}
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <div
        class="row"
        class:selected={selection.includes(entry.path)}
        class:cut={ui.clip?.mode === "cut" && clipHere?.entries.some((c) => c.path === entry.path)}
        class:dim={entry.name.startsWith(".")}
        role="option"
        tabindex="-1"
        aria-selected={selection.includes(entry.path)}
        data-path={entry.path}
        data-dir={entry.isDir ? entry.path : undefined}
        onclick={(e) => select(e, entry)}
        ondblclick={() => open(entry)}
        oncontextmenu={(e) => rowMenu(e, entry)}
        onpointerdown={(e) => onRowPointerDown(e, entry)}
      >
        <span class="col name">
          <span class="glyph" class:folder={entry.isDir}><Icon name={entry.isDir ? "folder" : "file"} size={15} /></span>
          {#if renaming === entry.path}
            <input class="rename" bind:value={renameDraft} use:focusRename onkeydown={onRenameKey} onblur={commitRename}
              onclick={(e) => e.stopPropagation()} ondblclick={(e) => e.stopPropagation()} spellcheck="false" />
          {:else}
            <span class="label">{entry.name}</span>
          {/if}
          {#if entry.isSymlink}<span class="link" title="Symbolic link"><Icon name="link" size={11} /></span>{/if}
        </span>
        <span class="col size">{entry.isDir ? "—" : formatBytes(entry.size)}</span>
        <span class="col date">{formatDate(entry.modified)}</span>
        {#if side === "remote"}<span class="col perms mono">{entry.perms}</span>{/if}
      </div>
    {/each}
    {#if !sorted.length && !loading && !error}
      <p class="empty">This folder is empty</p>
    {/if}
  </div>

  {#each copies as c (c.ticket)}
    <div class="copying" role="status">
      <span class="spinner"></span>
      <span class="what">{c.stopping ? "Stopping…" : `Copying ${c.label} on the server`}{#if c.total > 1 && !c.stopping} · {c.done} of {c.total}{/if}</span>
      <button class="sv-mini" disabled={c.stopping} onclick={() => stopCopy(c.ticket)}>Stop</button>
    </div>
  {/each}
  <div class="status">{summary}</div>
</div>

<style>
  .pane {
    position: relative;
    flex: 1 1 0;
    min-width: 0;
    /* Columns drop out as the pane narrows, so names always have room. */
    container-type: inline-size;
    display: flex;
    flex-direction: column;
  }
  .pane::after {
    content: "";
    position: absolute;
    inset: 4px;
    border-radius: 10px;
    border: 2px solid var(--accent);
    background: var(--accent-soft);
    opacity: 0;
    pointer-events: none;
    transition: opacity 0.15s;
  }
  .pane.drop::after {
    opacity: 1;
  }

  .bar {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 8px 10px 4px 14px;
  }
  .side {
    margin-right: 8px;
    font-weight: 650;
    font-size: 13px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 30px;
  }
  .grow {
    flex: 1;
  }
  .send {
    height: 26px;
    margin-left: 6px;
    padding: 0 11px 0 8px;
    display: flex;
    align-items: center;
    gap: 5px;
    border-radius: 7px;
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 550;
    transition: opacity 0.15s, transform 0.12s var(--ease), background 0.12s;
  }
  .send:hover {
    background: color-mix(in srgb, var(--accent) 88%, white);
  }
  .send:active {
    transform: scale(0.96);
  }
  .send:disabled {
    background: var(--control-hover);
    color: var(--text-3);
    pointer-events: none;
  }
  .starred {
    color: #ffd426;
  }
  .starred :global(path) {
    fill: currentColor;
  }
  .spin :global(svg) {
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .pathbar {
    padding: 2px 12px 8px;
  }
  .crumbs {
    height: 26px;
    display: flex;
    align-items: center;
    gap: 1px;
    padding: 0 4px;
    border-radius: 7px;
    background: var(--control);
    overflow: hidden;
    cursor: text;
  }
  .pathbar .field {
    height: 26px;
    font-size: 12px;
  }
  .crumb {
    padding: 2px 5px;
    border-radius: 5px;
    color: var(--text-2);
    white-space: nowrap;
    flex: none;
    transition: background 0.1s, color 0.1s;
  }
  .crumb.last {
    color: var(--text);
    font-weight: 500;
  }
  .crumb:hover {
    background: var(--control-hover);
    color: var(--text);
  }
  .sep {
    color: var(--text-3);
    flex: none;
  }

  .error {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 12px 8px;
    padding: 6px 6px 6px 10px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--red) 16%, transparent);
    user-select: text;
  }
  .error span {
    flex: 1;
  }
  .error :global(svg) {
    color: var(--red);
  }

  .head,
  .row {
    display: flex;
    align-items: center;
    padding: 0 6px 0 8px;
  }
  .head {
    height: 24px;
    margin: 0 6px;
    font-size: 11px;
    font-weight: 550;
    color: var(--text-2);
    box-shadow: inset 0 -0.5px 0 var(--separator), inset 0 0.5px 0 var(--separator);
  }
  .head .col {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 100%;
  }
  .head .size {
    justify-content: flex-end;
  }
  .arrow {
    display: inline-grid;
    transition: transform 0.2s var(--ease);
  }
  .arrow.desc {
    transform: rotate(180deg);
  }

  .col {
    padding: 0 6px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .col.name {
    flex: 1;
    min-width: 0;
    text-align: left;
  }
  .col.size {
    width: 78px;
    flex: none;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .col.date {
    width: 132px;
    flex: none;
  }
  .col.perms {
    width: 92px;
    flex: none;
    font-size: 11px;
  }

  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 2px 6px 6px;
    transition: opacity 0.15s;
  }
  .list:focus-visible {
    outline: none;
  }
  .list.busy {
    opacity: 0.6;
  }
  .row {
    height: 26px;
    border-radius: 6px;
    color: var(--text-2);
  }
  .row:focus-visible {
    outline: none;
  }
  .row:nth-child(even) {
    background: var(--row-alt);
  }
  .row .name {
    display: flex;
    align-items: center;
    gap: 7px;
    color: var(--text);
  }
  .row.parent .name {
    color: var(--text-2);
    font-weight: 600;
    letter-spacing: 0.08em;
  }
  /* While dragging, folders under the pointer show where the items will go. */
  .list.dragging .row[data-dir]:hover {
    background: var(--accent) !important;
    color: #fff;
  }
  .list.dragging .row[data-dir]:hover .name,
  .list.dragging .row[data-dir]:hover .glyph {
    color: #fff !important;
  }
  .row.cut {
    opacity: 0.45;
  }
  .rename {
    flex: 1;
    min-width: 0;
    height: 20px;
    margin-left: -3px;
    padding: 0 4px;
    border: 0;
    border-radius: 4px;
    background: var(--bg-window);
    color: var(--text);
    font: inherit;
    box-shadow: 0 0 0 2px var(--accent);
    user-select: text;
  }
  .row.parent:hover {
    background: var(--control);
  }
  .row.dim .name {
    color: var(--text-2);
  }
  .label {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .glyph {
    color: var(--text-3);
    flex: none;
  }
  .glyph.folder {
    color: var(--folder);
  }
  .glyph.folder :global(path) {
    fill: color-mix(in srgb, currentColor 28%, transparent);
  }
  .link {
    color: var(--text-3);
    flex: none;
  }
  .row.selected {
    background: var(--control-active);
  }
  .list:focus .row.selected,
  .list:focus-within .row.selected {
    background: var(--accent);
    color: rgba(255, 255, 255, 0.85);
  }
  .list:focus .row.selected .name,
  .list:focus .row.selected .glyph,
  .list:focus .row.selected .link,
  .list:focus-within .row.selected .name,
  .list:focus-within .row.selected .glyph,
  .list:focus-within .row.selected .link {
    color: #fff;
  }

  @container (max-width: 560px) {
    .col.perms {
      display: none;
    }
  }
  @container (max-width: 420px) {
    .col.date {
      display: none;
    }
  }
  @container (max-width: 260px) {
    .col.size {
      display: none;
    }
  }
  .empty {
    margin: 40px 0;
    text-align: center;
    color: var(--text-3);
  }

  .copying {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 8px 5px 14px;
    font-size: 12px;
    color: var(--text-2);
    box-shadow: inset 0 0.5px 0 var(--separator);
  }
  .copying .what {
    flex: 1;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .copying .spinner {
    width: 13px;
    height: 13px;
    flex: none;
    border-radius: 50%;
    border: 2px solid var(--control-active);
    border-top-color: var(--text-2);
    animation: spin 0.7s linear infinite;
  }

  .status {
    flex: none;
    height: 24px;
    display: grid;
    place-items: center;
    font-size: 11px;
    color: var(--text-3);
    box-shadow: inset 0 0.5px 0 var(--separator);
  }
</style>
