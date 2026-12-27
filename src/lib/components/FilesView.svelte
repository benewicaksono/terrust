<script lang="ts">
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { onMount, tick } from "svelte";
  import { dragResize, storedNumber } from "../resize";
  import { api, type Entry, type LocalInfo, type NewJob } from "../api";
  import { confirmDialog, openEditor, profileById, tabOpen, toast, ui, type FilesTab } from "../state.svelte";
  import CompareSheet from "./CompareSheet.svelte";
  import SearchSheet from "./SearchSheet.svelte";
  import FilePane from "./FilePane.svelte";
  import Icon from "./Icon.svelte";

  let { tab, active }: { tab: FilesTab; active: boolean } = $props();

  let status = $state<"connecting" | "ready" | "error">("connecting");
  let failure = $state("");
  let local = $state<LocalInfo | null>(null);
  let remoteHome = $state("/");

  let localPath = $state("");
  let remotePath = $state("");
  let localEntries = $state<Entry[]>([]);
  let remoteEntries = $state<Entry[]>([]);
  let localPane = $state<FilePane>();
  let remotePane = $state<FilePane>();
  let desktopDrop = $state(false);

  const profile = $derived(profileById(tab.profileId));

  async function connect() {
    status = "connecting";
    try {
      local ??= await api.localInfo();
      if (tab.fsId && (await api.fsAlive(tab.fsId))) {
        // Adopted from another window: the session is already open.
        remoteHome = await api.fsRealpath(tab.fsId, ".");
      } else {
        const opened = await api.fsOpen(tab.profileId, !!tab.asRoot);
        if (!tabOpen(tab)) {
          api.fsClose(opened.id);
          return;
        }
        tab.fsId = opened.id;
        remoteHome = tab.startPath || opened.home;
      }
      status = "ready";
    } catch (e) {
      failure = String(e);
      status = "error";
    }
  }

  /** The server connection dropped: open a new one in place, quietly. */
  let reviving: Promise<void> | null = null;
  function revive(): Promise<void> {
    reviving ??= (async () => {
      try {
        const opened = await api.fsOpen(tab.profileId, !!tab.asRoot);
        if (!tabOpen(tab)) {
          api.fsClose(opened.id);
          return;
        }
        if (tab.fsId) api.fsClose(tab.fsId);
        tab.fsId = opened.id;
        await tick();
      } finally {
        reviving = null;
      }
    })();
    return reviving;
  }

  // The share of the width the local pane takes; drag the divider to change it.
  let split = $state(storedNumber("filesSplit", 0.5));
  let box = $state<HTMLDivElement>();
  function resizeSplit(e: PointerEvent) {
    const from = split;
    const width = box!.clientWidth;
    dragResize(e, "x", (d) => (split = Math.max(0.2, Math.min(0.8, from + d / width))), () =>
      localStorage.setItem("filesSplit", String(split)),
    );
  }

  let comparing = $state(false);
  let searchDir = $state<string | null>(null);

  function toggleBookmark(path: string) {
    if (!profile) return;
    const list = profile.bookmarks.includes(path) ? profile.bookmarks.filter((b) => b !== path) : [...profile.bookmarks, path].sort();
    api.profileSetBookmarks(profile.id, list).catch(toast);
  }

  function compareWithOther(from: "local" | "remote", entry: Entry) {
    const otherDir = from === "local" ? remotePath : localPath;
    const otherPath = from === "local" ? joinWith("/", otherDir, entry.name) : joinWith(local!.separator, otherDir, entry.name);
    const here = { side: from, path: entry.path, fsId: tab.fsId, label: `${from === "local" ? "This computer" : tab.title}: ${entry.name}` };
    const there = { side: from === "local" ? "remote" as const : "local" as const, path: otherPath, fsId: tab.fsId, label: `${from === "local" ? tab.title : "This computer"}: ${entry.name}` };
    ui.diff = from === "local" ? { left: there, right: here } : { left: here, right: there };
  }

  function joinWith(separator: string, dir: string, name: string) {
    return dir.endsWith(separator) ? dir + name : dir + separator + name;
  }

  /** Queue `items` from one side to the other, asking first if anything would be replaced. */
  async function send(from: "local" | "remote", items: Entry[], intoDir?: string) {
    if (!items.length || !local) return;
    const upload = from === "local";
    const separator = upload ? "/" : local.separator;
    const destination = intoDir ?? (upload ? remotePath : localPath);
    if (!destination) {
      toast("Open a folder in the local pane to download into.");
      return;
    }

    // Only the folder on screen is known; a transfer into a subfolder isn't checked.
    const visible = upload ? remoteEntries : localEntries;
    const shown = destination === (upload ? remotePath : localPath);
    const fold = (s: string) => (!upload && local!.separator === "\\" ? s.toLowerCase() : s);
    const taken = new Set(shown ? visible.map((e) => fold(e.name)) : []);
    const clashes = items.filter((i) => taken.has(fold(i.name)));
    if (clashes.length) {
      const ok = await confirmDialog({
        title: clashes.length === 1 ? `Replace “${clashes[0].name}”?` : `Replace ${clashes.length} items?`,
        message: `${clashes.length === 1 ? "An item" : "Items"} with the same name already exist in ${destination}. Files there will be overwritten.`,
        confirm: "Replace",
        danger: true,
      });
      if (!ok) return;
    }

    const jobs: NewJob[] = items.map((item) => ({
      profileId: tab.profileId,
      direction: upload ? "upload" : "download",
      local: upload ? item.path : joinWith(separator, destination, item.name),
      remote: upload ? joinWith("/", destination, item.name) : item.path,
      isDir: item.isDir,
    }));
    try {
      await api.transferEnqueue(jobs);
      ui.transfersOpen = true;
    } catch (e) {
      toast(e);
    }
  }

  // Refresh the panes as transfers for this server complete.
  const finished = $derived(ui.jobs.filter((j) => j.profileId === tab.profileId && j.status === "done").length);
  // Start from what is already done, so opening a tab isn't taken for news.
  // svelte-ignore state_referenced_locally
  let seen = finished;
  $effect(() => {
    if (finished > seen) {
      const timer = setTimeout(() => {
        localPane?.refresh();
        remotePane?.refresh();
      }, 250);
      seen = finished;
      return () => clearTimeout(timer);
    }
    seen = finished;
  });

  // Show files saved from the built-in editor straight away.
  function onFileSaved(e: Event) {
    const { side, profileId } = (e as CustomEvent).detail;
    if (side === "local") localPane?.refresh();
    else if (profileId === tab.profileId) remotePane?.refresh();
  }

  onMount(() => {
    connect();
    window.addEventListener("terrust:file-saved", onFileSaved);
    // Files dragged in from Explorer or the desktop are uploaded to the remote folder.
    const stop = getCurrentWebview().onDragDropEvent(async (event) => {
      if (!active || status !== "ready") return;
      const payload = event.payload;
      if (payload.type === "enter" || payload.type === "over") desktopDrop = true;
      else if (payload.type === "leave") desktopDrop = false;
      else if (payload.type === "drop") {
        desktopDrop = false;
        const kinds = await api.localKinds(payload.paths);
        const items: Entry[] = payload.paths.map((path, i) => ({
          name: path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? path,
          path, isDir: kinds[i], isSymlink: false, size: 0, modified: 0, perms: "",
          mode: 0, owner: "", group: "", uid: null, gid: null,
        }));
        send("local", items);
      }
    });
    return () => {
      window.removeEventListener("terrust:file-saved", onFileSaved);
      stop.then((off) => off());
    };
  });
</script>

<div class="files" bind:this={box}>
  {#if status === "ready" && local && tab.fsId}
    <div class="slot" style:flex-grow={split}>
    <FilePane
      bind:this={localPane}
      side="local"
      title="This Computer"
      start={local.home}
      separator={local.separator}
      bind:path={localPath}
      bind:entries={localEntries}
      onTransfer={(items, into) => send("local", items, into)}
      onPasteAcross={(items, into) => send("remote", items, into)}
      profileId={tab.profileId}
      onCompareWithOther={(e) => compareWithOther("local", e)}
    />
    </div>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="divider" onpointerdown={resizeSplit} ondblclick={() => { split = 0.5; localStorage.removeItem("filesSplit"); }}
      title="Drag to resize · double-click to reset"></div>
    <div class="remote" style:flex-grow={1 - split}>
      <FilePane
        bind:this={remotePane}
        side="remote"
        title={tab.asRoot ? `${tab.title} (root)` : profile?.sudo ? `${tab.title} (${profile.sudoUser || "root"})` : tab.title}
        asRoot={!!tab.asRoot}
        fsId={tab.fsId}
        profileId={tab.profileId}
        onLost={revive}
        start={remoteHome}
        bind:path={remotePath}
        bind:entries={remoteEntries}
        onTransfer={(items, into) => send("remote", items, into)}
        onPasteAcross={(items, into) => send("local", items, into)}
        bookmarks={profile?.bookmarks ?? []}
        onToggleBookmark={toggleBookmark}
        onSearch={(dir) => (searchDir = dir)}
        onCompareFolders={() => (localPath ? (comparing = true) : toast("Open a folder on this computer first."))}
        onCompareWithOther={(e) => compareWithOther("remote", e)}
      />
      {#if desktopDrop}
        <div class="desktop-drop">
          <div><Icon name="arrow-up" size={22} /><span>Drop to upload to {remotePath}</span></div>
        </div>
      {/if}
    </div>
  {:else if status === "connecting"}
    <div class="state">
      <div class="spinner"></div>
      <p>Connecting to {tab.title}…</p>
    </div>
  {:else}
    <div class="state">
      <span class="bad"><Icon name="warning" size={30} /></span>
      <h2>Couldn’t open files on {tab.title}</h2>
      <p class="reason">{failure}</p>
      <button class="btn primary" onclick={connect}>Try Again</button>
    </div>
  {/if}
</div>

{#if comparing && tab.fsId && local}
  <CompareSheet profileId={tab.profileId} fsId={tab.fsId} localDir={localPath} remoteDir={remotePath} separator={local.separator} onclose={() => { comparing = false; localPane?.refresh(); remotePane?.refresh(); }} />
{/if}
{#if searchDir && tab.fsId}
  <SearchSheet fsId={tab.fsId} dir={searchDir} onclose={() => (searchDir = null)}
    onreveal={(p) => remotePane?.reveal(p)}
    onopen={(p) => openEditor({ side: "remote", path: p, profileId: tab.profileId, fsId: tab.fsId, asRoot: !!tab.asRoot })} />
{/if}

<style>
  .files {
    position: absolute;
    inset: 0;
    display: flex;
  }
  .slot {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
  }
  .divider {
    position: relative;
    width: 1px;
    flex: none;
    background: var(--separator);
    cursor: col-resize;
  }
  .divider::before {
    content: "";
    position: absolute;
    inset: 0 -4px;
    z-index: 2;
  }
  .divider:hover {
    background: var(--accent);
  }
  .remote {
    position: relative;
    flex: 1 1 0;
    min-width: 0;
    display: flex;
  }

  .desktop-drop {
    position: absolute;
    inset: 4px;
    display: grid;
    place-items: center;
    border-radius: 10px;
    border: 2px dashed var(--accent);
    background: color-mix(in srgb, var(--bg-window) 80%, var(--accent));
    animation: fade 0.15s ease-out;
  }
  .desktop-drop div {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    color: var(--text);
    font-weight: 550;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }

  .state {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 24px;
    text-align: center;
    color: var(--text-2);
  }
  .state h2 {
    margin: 4px 0 0;
    font-size: 15px;
    font-weight: 600;
    color: var(--text);
  }
  .state p {
    margin: 0;
  }
  .reason {
    max-width: 460px;
    user-select: text;
    margin-bottom: 8px !important;
  }
  .bad {
    color: var(--orange);
  }
  .spinner {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    border: 2.5px solid var(--control-active);
    border-top-color: var(--text-2);
    animation: spin 0.7s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
