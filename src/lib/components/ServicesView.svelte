<script lang="ts">
  import { Channel, invoke } from "@tauri-apps/api/core";
  import { onMount, tick } from "svelte";
  import { api, formatBytes, type Unit, type UnitFile } from "../api";
  import { confirmDialog, openEditor, openFiles, profileById, showMenu, tabOpen, toast, ui, type MenuItem, type ServicesTab } from "../state.svelte";
  import { untrack } from "svelte";
  import { dragResize, storedNumber } from "../resize";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";

  let { tab, active }: { tab: ServicesTab; active: boolean } = $props();

  let status = $state<"connecting" | "ready" | "error">("connecting");
  let failure = $state("");
  let units = $state<Unit[]>([]);
  let query = $state("");
  let filter = $state<"all" | "running" | "failed" | "enabled">("all");
  let detail = $state<Record<string, string> | null>(null);
  let busy = $state<string | null>(null);
  let view = $state<"logs" | "unit">("logs");

  const profile = $derived(profileById(tab.profileId));
  const short = (name: string) => name.replace(/\.service$/, "");

  // ---- connection ---------------------------------------------------------------

  async function connect() {
    status = "connecting";
    try {
      // A tab moved from another window brings its session; reuse it if it still works.
      if (tab.svcId) {
        try {
          await api.svcList(tab.svcId);
        } catch {
          tab.svcId = null;
        }
      }
      if (!tab.svcId) {
        const id = await api.svcOpen(tab.profileId);
        if (!tabOpen(tab)) {
          api.svcClose(id);
          return;
        }
        tab.svcId = id;
      }
      status = "ready";
      await refreshList();
      if (tab.selected) select(tab.selected);
    } catch (e) {
      failure = String(e).replace(/^SESSION_CLOSED:\s*/, "");
      status = "error";
    }
  }

  /** Run a call; if the connection dropped, reconnect once and try again. */
  let reopening: Promise<string> | null = null;
  async function call<T>(work: (id: string) => Promise<T>): Promise<T> {
    try {
      return await work(tab.svcId!);
    } catch (e) {
      if (!String(e).startsWith("SESSION_CLOSED")) throw e;
      // Calls that fail together share one reconnect.
      reopening ??= api.svcOpen(tab.profileId).then((id) => {
        if (!tabOpen(tab)) {
          api.svcClose(id);
          throw new Error("The tab was closed");
        }
        tab.svcId = id;
        return id;
      }).finally(() => (reopening = null));
      return await work(await reopening);
    }
  }

  let listing = false;
  let polling = false;
  async function refreshList() {
    if (listing || !tab.svcId) return;
    listing = true;
    try {
      units = await call((id) => api.svcList(id));
    } catch (e) {
      toast(e);
    } finally {
      listing = false;
    }
  }

  async function refreshDetail() {
    if (!tab.selected || !tab.svcId) return;
    const unit = tab.selected;
    try {
      const d = await call((id) => api.svcShow(id, unit));
      if (tab.selected === unit) detail = d;
    } catch {}
  }

  onMount(() => {
    connect();
    // Keep states fresh while the tab is in front.
    const timer = setInterval(async () => {
      if (!active || status !== "ready" || busy || polling) return;
      polling = true;
      try {
        await refreshList();
        await refreshDetail();
      } finally {
        polling = false;
      }
    }, 4000);
    return () => {
      clearInterval(timer);
      stopLive();
    };
  });

  // ---- files behind a service ---------------------------------------------------

  const SYSTEM_BIN = /^\/(usr\/)?(s?bin|lib|lib64|libexec)\//;

  /** Editable files a service uses: its unit file, scripts it runs, environment files. */
  function serviceFiles(d: Record<string, string> | null) {
    if (!d) return [] as { label: string; path: string; dir: boolean; edit: boolean }[];
    const out: { label: string; path: string; dir: boolean; edit: boolean }[] = [];
    if (d.FragmentPath) out.push({ label: "Unit file", path: d.FragmentPath, dir: false, edit: true });
    for (const drop of (d.DropInPaths ?? "").split(/\s+/).filter(Boolean)) out.push({ label: "Drop-in", path: drop, dir: false, edit: true });
    const argv = d.ExecStart?.match(/argv\[\]=([^;]*)/)?.[1].trim().split(/\s+/) ?? [];
    for (const token of argv) {
      if (!token.startsWith("/") || token.includes("$")) continue;
      // Interpreters and system programs are shown but not offered for editing.
      out.push({ label: SYSTEM_BIN.test(token) ? "Program" : "Script", path: token, dir: false, edit: !SYSTEM_BIN.test(token) });
    }
    for (const env of (d.EnvironmentFiles ?? "").split(/\s*\)\s*/)) {
      const path = env.trim().replace(/^-/, "").split(/\s+/)[0];
      if (path?.startsWith("/")) out.push({ label: "Environment file", path, dir: false, edit: true });
    }
    if (d.WorkingDirectory?.startsWith("/")) out.push({ label: "Working directory", path: d.WorkingDirectory, dir: true, edit: false });
    const seen = new Set<string>();
    return out.filter((f) => !seen.has(f.path) && seen.add(f.path));
  }

  const files = $derived(serviceFiles(detail));
  const parentDir = (path: string) => path.replace(/\/[^/]*$/, "") || "/";

  function editFile(path: string) {
    openEditor({ side: "remote", path, profileId: tab.profileId, asRoot: true });
  }

  function showInFiles(path: string, dir: boolean) {
    if (profile) openFiles(profile, { path: dir ? path : parentDir(path), asRoot: true });
  }

  function fileItems(list: typeof files): MenuItem[] {
    return list.flatMap((f) => [
      ...(f.edit ? [{ label: `Edit ${f.label} — ${f.path.split("/").pop()}`, icon: "edit", action: () => editFile(f.path) }] : []),
      { label: `Show ${f.dir ? f.label : f.label + " folder"} in Files`, icon: "folder", action: () => showInFiles(f.path, f.dir) },
    ]);
  }

  // ---- resizable list --------------------------------------------------------------

  let listWidth = $state(storedNumber("svcListWidth", 290));
  function resizeList(e: PointerEvent) {
    const from = listWidth;
    dragResize(e, "x", (d) => (listWidth = Math.round(Math.max(200, Math.min(560, from + d)))), () =>
      localStorage.setItem("svcListWidth", String(listWidth)),
    );
  }

  // ---- list ---------------------------------------------------------------------

  const counts = $derived({
    all: units.length,
    running: units.filter((u) => u.sub === "running").length,
    failed: units.filter((u) => u.active === "failed").length,
    enabled: units.filter((u) => u.fileState === "enabled").length,
  });

  const filters = [
    ["all", "All"],
    ["running", "Running"],
    ["failed", "Failed"],
    ["enabled", "At Boot"],
  ] as const;

  const shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return units.filter((u) => {
      if (filter === "running" && u.sub !== "running") return false;
      if (filter === "failed" && u.active !== "failed") return false;
      if (filter === "enabled" && u.fileState !== "enabled") return false;
      return !q || u.name.toLowerCase().includes(q) || u.description.toLowerCase().includes(q);
    });
  });

  function tone(activeState: string, sub: string) {
    if (activeState === "failed") return "bad";
    if (sub === "running") return "good";
    if (["activating", "deactivating", "reloading"].includes(activeState)) return "busy";
    if (activeState === "active") return "ok";
    return "off";
  }

  /** Unsaved changes in the Unit File view: ask before throwing them away. */
  async function keepEdits(): Promise<boolean> {
    if (!unitFile || unitText === unitFile.text) return false;
    const discard = await confirmDialog({
      title: "Discard your changes to the unit file?",
      message: "They haven’t been saved.",
      confirm: "Discard",
      danger: true,
    });
    return !discard;
  }

  async function select(name: string) {
    if (await keepEdits()) return;
    if (tab.selected !== name) {
      stopLive();
      detail = null;
      unitFile = null;
      logs = [];
    }
    tab.selected = name;
    await refreshDetail();
    if (view === "logs") loadLogs();
    else loadUnit();
  }

  function onListKey(e: KeyboardEvent) {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const index = shown.findIndex((u) => u.name === tab.selected);
    const next = shown[Math.max(0, Math.min(shown.length - 1, index + (e.key === "ArrowDown" ? 1 : -1)))];
    if (!next) return;
    select(next.name);
    tick().then(() => document.querySelector(`[data-unit="${CSS.escape(next.name)}"]`)?.scrollIntoView({ block: "nearest" }));
  }

  // ---- actions ------------------------------------------------------------------

  const done: Record<string, string> = {
    start: "Started", stop: "Stopped", restart: "Restarted", reload: "Reloaded", enable: "Enabled at boot:",
    disable: "Disabled at boot:", "enable-now": "Enabled and started", "disable-now": "Disabled and stopped",
    mask: "Masked", unmask: "Unmasked", "reset-failed": "Cleared the failed state of", "daemon-reload": "Reloaded systemd",
  };

  async function act(action: string, unit: string | null = tab.selected) {
    if (action === "stop" || action === "disable-now" || action === "mask") {
      const ok = await confirmDialog({
        title: `${action === "mask" ? "Mask" : "Stop"} ${short(unit!)}?`,
        message: action === "mask"
          ? "A masked service can’t be started at all — not by hand, not at boot — until it is unmasked."
          : "Anything that depends on it stops working until it is started again.",
        confirm: action === "mask" ? "Mask" : "Stop",
        danger: true,
      });
      if (!ok) return;
    }
    busy = action;
    try {
      await call((id) => api.svcAction(id, unit, action));
      toast(action === "daemon-reload" ? done[action] : `${done[action]} ${short(unit!)}`, true);
    } catch (e) {
      toast(e);
    } finally {
      busy = null;
      refreshList();
      refreshDetail();
    }
  }

  function moreMenu(e: MouseEvent) {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const d = detail;
    const masked = d?.UnitFileState === "masked" || d?.LoadState === "masked";
    const items: MenuItem[] = [
      { label: "Enable and Start", icon: "play", action: () => act("enable-now") },
      { label: "Disable and Stop", icon: "stop", action: () => act("disable-now") },
      { separator: true },
      { label: "Reload Configuration", action: () => act("reload") },
      { label: "Reset Failed State", disabled: d?.ActiveState !== "failed", action: () => act("reset-failed") },
      masked ? { label: "Unmask", action: () => act("unmask") } : { label: "Mask…", action: () => act("mask") },
      { separator: true },
      { label: "Edit Unit File Here", icon: "edit", action: () => setView("unit") },
      ...fileItems(files),
      { label: "Copy Name", icon: "copy", action: () => navigator.clipboard.writeText(tab.selected ?? "") },
      { separator: true },
      { label: "Delete Service…", icon: "trash", danger: true, action: removeService },
    ];
    ui.menu = { x: rect.right - 220, y: rect.bottom + 6, items };
  }

  async function rowMenu(e: MouseEvent, u: Unit) {
    e.preventDefault();
    e.stopPropagation();
    const at = { x: e.clientX, y: e.clientY };
    await select(u.name);
    const fileList = tab.selected === u.name ? serviceFiles(detail) : [];
    ui.menu = { ...at, items: [
      ...fileItems(fileList),
      ...(fileList.length ? [{ separator: true }] : []),
      { label: "Start", icon: "play", action: () => act("start", u.name) },
      { label: "Stop", icon: "stop", action: () => act("stop", u.name) },
      { label: "Restart", icon: "retry", action: () => act("restart", u.name) },
      { separator: true },
      u.fileState === "enabled"
        ? { label: "Disable at Boot", action: () => act("disable", u.name) }
        : { label: "Enable at Boot", disabled: ["static", "masked", ""].includes(u.fileState), action: () => act("enable", u.name) },
      { separator: true },
      { label: "Copy Name", icon: "copy", action: () => navigator.clipboard.writeText(u.name) },
    ] };
  }

  async function removeService() {
    const unit = tab.selected;
    if (!unit) return;
    const ok = await confirmDialog({
      title: `Delete ${short(unit)}?`,
      message: "It will be stopped, disabled, and its unit file in /etc/systemd/system removed. This can’t be undone.",
      confirm: "Delete",
      danger: true,
    });
    if (!ok) return;
    busy = "delete";
    try {
      await call((id) => api.svcDeleteUnit(id, unit));
      toast(`Deleted ${short(unit)}`, true);
      stopLive();
      tab.selected = null;
      detail = null;
    } catch (e) {
      toast(e);
    } finally {
      busy = null;
      refreshList();
    }
  }

  // ---- logs -----------------------------------------------------------------------

  let logs = $state<string[]>([]);
  let since = $state("boot");
  let lineCount = $state(500);
  let live = $state(false);
  let followId: string | null = null;
  let logQuery = $state("");
  let onlyMatches = $state(false);
  let wrap = $state(localStorage.getItem("svcLogWrap") !== "0");
  $effect(() => localStorage.setItem("svcLogWrap", wrap ? "1" : "0"));
  let hitIndex = $state(0);
  let logBox = $state<HTMLDivElement>();
  let atBottom = true;
  let loadingLogs = $state(false);
  const MAX_LINES = 20000;

  const keep = (l: string) => l && !l.startsWith("-- ");

  async function loadLogs() {
    const unit = tab.selected;
    if (!unit) return;
    loadingLogs = true;
    try {
      const text = await call((id) => api.svcLogs(id, unit, lineCount, since));
      if (tab.selected !== unit) return;
      logs = text.split("\n").filter(keep);
      await tick();
      scrollToBottom();
    } catch (e) {
      logs = [String(e)];
    } finally {
      loadingLogs = false;
    }
  }

  function scrollToBottom() {
    if (logBox) logBox.scrollTop = logBox.scrollHeight;
  }

  async function startLive() {
    const unit = tab.selected;
    if (!unit || followId) return;
    const sink = new Channel<string>();
    let partial = "";
    sink.onmessage = async (chunk) => {
      if (tab.selected !== unit) return;
      const parts = (partial + chunk).split("\n");
      partial = parts.pop() ?? "";
      const fresh = parts.filter(keep);
      if (!fresh.length) return;
      logs.push(...fresh);
      if (logs.length > MAX_LINES) logs.splice(0, logs.length - MAX_LINES);
      if (atBottom) {
        await tick();
        scrollToBottom();
      }
    };
    const token = ++liveToken;
    try {
      const id = await call((sid) => invoke<string>("svc_follow", { id: sid, unit, sink }));
      // Stopped, or another unit chosen, while it was starting.
      if (token !== liveToken || tab.selected !== unit || !tabOpen(tab)) {
        api.svcUnfollow(id).catch(() => {});
        return;
      }
      followId = id;
      live = true;
      atBottom = true;
      scrollToBottom();
    } catch (e) {
      toast(e);
    }
  }

  let liveToken = 0;
  function stopLive() {
    liveToken++;
    if (followId) api.svcUnfollow(followId).catch(() => {});
    followId = null;
    live = false;
  }

  function onLogScroll() {
    if (logBox) atBottom = logBox.scrollHeight - logBox.scrollTop - logBox.clientHeight < 30;
  }

  const needle = $derived(logQuery.trim().toLowerCase());
  const hits = $derived.by(() => {
    if (!needle) return [] as number[];
    const out: number[] = [];
    logs.forEach((line, i) => line.toLowerCase().includes(needle) && out.push(i));
    return out;
  });
  const visible = $derived(onlyMatches && needle ? hits.map((i) => ({ i, line: logs[i] })) : logs.map((line, i) => ({ i, line })));

  // A new search starts at the last match; new live lines don't move the cursor.
  $effect(() => {
    needle;
    hitIndex = untrack(() => Math.max(0, hits.length - 1));
  });

  async function jump(step: number) {
    if (!hits.length) return;
    hitIndex = (hitIndex + step + hits.length) % hits.length;
    await tick();
    logBox?.querySelector(`[data-line="${hits[hitIndex]}"]`)?.scrollIntoView({ block: "center" });
  }

  function segments(text: string): { text: string; mark: boolean }[] {
    if (!needle) return [{ text, mark: false }];
    const out: { text: string; mark: boolean }[] = [];
    const lower = text.toLowerCase();
    let at = 0;
    for (let i = lower.indexOf(needle); i !== -1; i = lower.indexOf(needle, i + needle.length)) {
      if (i > at) out.push({ text: text.slice(at, i), mark: false });
      out.push({ text: text.slice(i, i + needle.length), mark: true });
      at = i + needle.length;
    }
    if (at < text.length) out.push({ text: text.slice(at), mark: false });
    return out;
  }

  function level(line: string) {
    if (/\b(error|err|fail(ed|ure)?|fatal|panic|exception|critical|denied)\b/i.test(line)) return "err";
    if (/\bwarn(ing)?\b/i.test(line)) return "warn";
    return "";
  }

  /** "2026-12-18T10:20:30+0700 rest" → a dim "12-18 10:20:30" and the message. */
  function split(line: string) {
    const m = line.match(/^(\d{4}-\d\d-\d\dT[\d:]+[+-]\d{2}:?\d{2})\s(.*)$/);
    return m ? { time: m[1].slice(5, 19).replace("T", " "), rest: m[2] } : { time: "", rest: line };
  }

  // ---- unit file ------------------------------------------------------------------

  let unitFile = $state<UnitFile | null>(null);
  let unitText = $state("");
  let restartAfter = $state(true);
  let savingUnit = $state(false);

  async function loadUnit() {
    const unit = tab.selected;
    if (!unit) return;
    try {
      const f = await call((id) => api.svcReadUnit(id, unit));
      if (tab.selected !== unit) return;
      unitFile = f;
      unitText = f.text;
    } catch (e) {
      toast(e);
    }
  }

  async function saveUnit() {
    const unit = tab.selected;
    if (!unit) return;
    const restart = restartAfter && detail?.ActiveState === "active";
    savingUnit = true;
    try {
      await call((id) => api.svcWriteUnit(id, unit, unitText, false, restart));
      toast(`Saved ${short(unit)} and reloaded systemd${restart ? "; restarted it" : ""}`, true);
      await loadUnit();
      refreshDetail();
    } catch (e) {
      toast(e);
    } finally {
      savingUnit = false;
    }
  }

  async function setView(v: "logs" | "unit") {
    if (v === "unit" && view === "unit" && (await keepEdits())) return;
    view = v;
    // Coming back to the unit file keeps unsaved edits; otherwise load it fresh.
    if (v === "unit" && (!unitFile || unitText === unitFile.text)) loadUnit();
    if (v === "logs" && !logs.length) loadLogs();
  }

  // ---- new service ----------------------------------------------------------------

  let creating = $state(false);
  let newName = $state("");
  let newText = $state("");
  let newEnable = $state(true);
  let newStart = $state(true);
  let newSheet = $state<Sheet>();

  function startCreate() {
    newName = "";
    newText = `[Unit]
Description=My service
After=network.target

[Service]
Type=simple
User=${profile?.username ?? "root"}
WorkingDirectory=/opt/myapp
ExecStart=/usr/bin/env python3 /opt/myapp/main.py
Restart=on-failure
RestartSec=3

[Install]
WantedBy=multi-user.target
`;
    creating = true;
  }

  async function create() {
    let name = newName.trim();
    if (!name) return;
    if (!name.endsWith(".service")) name += ".service";
    if (units.some((u) => u.name === name)) {
      toast(`${name} already exists — select it and edit its unit file instead.`);
      return;
    }
    busy = "create";
    try {
      await call((id) => api.svcWriteUnit(id, name, newText, newEnable, newStart));
      toast(`Created ${short(name)}`, true);
      newSheet?.close();
      await refreshList();
      select(name);
    } catch (e) {
      toast(e);
    } finally {
      busy = null;
    }
  }

  // ---- formatting -------------------------------------------------------------------

  const NONE = new Set(["", "[not set]", "18446744073709551615", "0"]);
  const bytes = (v?: string) => (v && !NONE.has(v) ? formatBytes(Number(v)) : "—");
  function cpu(v?: string) {
    if (!v || NONE.has(v)) return "—";
    const s = Number(v) / 1e9;
    return s < 60 ? `${s.toFixed(1)} s` : s < 3600 ? `${(s / 60).toFixed(1)} min` : `${(s / 3600).toFixed(1)} h`;
  }
  /** A monotonic stamp (µs since boot) as local time and "… ago". */
  function when(mono?: string) {
    const uptime = Number(detail?.Uptime);
    const stamp = Number(mono);
    if (!stamp || !uptime) return "—";
    const ago = Math.max(0, uptime - stamp / 1e6);
    const at = new Date(Date.now() - ago * 1000);
    const rel =
      ago < 90 ? `${Math.round(ago)} s ago` : ago < 5400 ? `${Math.round(ago / 60)} min ago`
      : ago < 172800 ? `${Math.round(ago / 3600)} h ago` : `${Math.round(ago / 86400)} days ago`;
    const sameDay = at.toDateString() === new Date().toDateString();
    const time = at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    return `${sameDay ? time : `${at.toLocaleDateString([], { day: "numeric", month: "short" })} ${time}`} · ${rel}`;
  }
  function execStart(v?: string) {
    const m = v?.match(/argv\[\]=([^;]*)/);
    return m ? m[1].trim() : v || "—";
  }

  const isActive = $derived(["active", "activating", "reloading"].includes(detail?.ActiveState ?? ""));
  const enabled = $derived(detail?.UnitFileState === "enabled");
  const canEnable = $derived(!!detail && !["static", "masked", "generated", "transient", "indirect", ""].includes(detail.UnitFileState ?? ""));
</script>

<div class="services">
  {#if status === "connecting"}
    <div class="state"><div class="spinner"></div><p>Connecting to {tab.title}…</p></div>
  {:else if status === "error"}
    <div class="state">
      <span class="bad"><Icon name="warning" size={30} /></span>
      <h2>Couldn’t load services on {tab.title}</h2>
      <p class="reason">{failure}</p>
      <button class="btn primary" onclick={connect}>Try Again</button>
    </div>
  {:else}
    <aside class="list-pane" style:width="{listWidth}px">
      <div class="search">
        <Icon name="search" size={13} />
        <input bind:value={query} placeholder="Search services" spellcheck="false" />
      </div>
      <div class="filters">
        {#each filters as [key, label]}
          <button class="chip" class:on={filter === key} class:alert={key === "failed" && counts.failed > 0} onclick={() => (filter = key)}>
            {label} <span>{counts[key]}</span>
          </button>
        {/each}
      </div>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <div class="units" tabindex="0" role="listbox" aria-label="Services" onkeydown={onListKey}>
        {#each shown as u (u.name)}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <div class="unit" class:selected={tab.selected === u.name} data-unit={u.name} role="option" tabindex="-1"
            aria-selected={tab.selected === u.name} onclick={() => select(u.name)} oncontextmenu={(e) => rowMenu(e, u)}>
            <span class="dot {tone(u.active, u.sub)}"></span>
            <span class="text">
              <span class="name">{short(u.name)}</span>
              <span class="desc">{u.description || `${u.active} · ${u.sub}`}</span>
            </span>
            {#if u.fileState === "enabled"}<span class="tag">boot</span>{/if}
            {#if u.fileState === "masked"}<span class="tag warn">masked</span>{/if}
          </div>
        {:else}
          <p class="empty">No services match.</p>
        {/each}
      </div>
      <footer>
        <button class="btn quiet" onclick={startCreate}><Icon name="plus" size={13} /> New Service</button>
        <div class="grow"></div>
        <button class="icon-btn" title="Reload systemd (daemon-reload)" aria-label="Daemon reload" disabled={!!busy} onclick={() => act("daemon-reload", null)}><Icon name="retry" size={14} /></button>
        <button class="icon-btn" title="Refresh list" aria-label="Refresh list" onclick={refreshList}><Icon name="refresh" size={14} /></button>
      </footer>
    </aside>
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="resizer" style:left="{listWidth}px" title="Drag to resize · double-click to reset"
      onpointerdown={resizeList} ondblclick={() => { listWidth = 290; localStorage.removeItem("svcListWidth"); }}></div>

    <section class="detail">
      {#if !tab.selected}
        <div class="state quiet">
          <Icon name="services" size={34} />
          <p>Select a service to see its status and logs.</p>
          <p class="small">{counts.running} running · {counts.failed} failed · {counts.all} total</p>
        </div>
      {:else}
        <header class="head">
          <div class="title">
            <h2>{short(tab.selected)}</h2>
            {#if detail}
              <span class="pill {tone(detail.ActiveState, detail.SubState)}">{detail.ActiveState} ({detail.SubState})</span>
            {/if}
          </div>
          <p class="description">{detail?.Description ?? ""}</p>
          <div class="actions">
            {#if isActive}
              <button class="btn" disabled={!!busy} onclick={() => act("stop")}><Icon name="stop" size={12} /> {busy === "stop" ? "Stopping…" : "Stop"}</button>
            {:else}
              <button class="btn primary" disabled={!!busy} onclick={() => act("start")}><Icon name="play" size={11} /> {busy === "start" ? "Starting…" : "Start"}</button>
            {/if}
            <button class="btn" disabled={!!busy} onclick={() => act("restart")}><Icon name="retry" size={12} /> {busy === "restart" ? "Restarting…" : "Restart"}</button>
            <div class="toggle" class:disabled={!canEnable || !!busy}
              title={canEnable ? "Start automatically at boot" : `This service is ${detail?.UnitFileState || "not installable"} and can’t be enabled`}>
              <button class="switch" class:on={enabled} role="switch" aria-checked={enabled} aria-label="Start at boot"
                disabled={!canEnable || !!busy} onclick={() => act(enabled ? "disable" : "enable")}><span></span></button>
              <span>Start at boot</span>
            </div>
            <div class="grow"></div>
            <button class="icon-btn" title="More actions" aria-label="More actions" onclick={moreMenu}><Icon name="more" size={15} /></button>
          </div>
        </header>

        {#if detail}
          <dl class="facts">
            <div><dt>Main PID</dt><dd class="mono">{detail.MainPID && detail.MainPID !== "0" ? detail.MainPID : "—"}</dd></div>
            <div><dt>Memory</dt><dd>{bytes(detail.MemoryCurrent)}</dd></div>
            <div><dt>CPU time</dt><dd>{cpu(detail.CPUUsageNSec)}</dd></div>
            <div><dt>Tasks</dt><dd>{detail.TasksCurrent && !NONE.has(detail.TasksCurrent) ? detail.TasksCurrent : "—"}</dd></div>
            <div><dt>{isActive ? "Running since" : "Stopped"}</dt><dd>{when(isActive ? detail.ActiveEnterTimestampMonotonic : detail.InactiveEnterTimestampMonotonic)}</dd></div>
            <div><dt>Restarts</dt><dd>{detail.NRestarts || "0"} · policy {detail.Restart || "no"}</dd></div>
            <div class="wide"><dt>Command</dt><dd class="mono" title={execStart(detail.ExecStart)}>{execStart(detail.ExecStart)}</dd></div>
            <div><dt>User</dt><dd>{detail.User || "root"}</dd></div>
            <div><dt>At boot</dt><dd>{detail.UnitFileState || "—"}</dd></div>
          </dl>
          {#if files.length}
            <div class="files">
              {#each files as f (f.path)}
                <div class="file">
                  <span class="kind">{f.label}</span>
                  <span class="fpath mono" title={f.path}><bdi>{f.path}</bdi></span>
                  {#if f.edit}
                    <button class="mini-btn" title="Edit as root{f.label === 'Unit file' || f.label === 'Drop-in' ? ' — systemd reloads after saving' : ''}" onclick={() => editFile(f.path)}><Icon name="edit" size={12} /> Edit</button>
                  {/if}
                  <button class="mini-btn" title="Open {f.dir ? 'this folder' : 'its folder'} in a Files tab (as root)" onclick={() => showInFiles(f.path, f.dir)}><Icon name="folder" size={12} /> Files</button>
                </div>
              {/each}
            </div>
          {/if}
        {/if}

        <div class="switcher">
          <div class="segmented">
            <div class="thumb" class:right={view === "unit"}></div>
            <button class:on={view === "logs"} onclick={() => setView("logs")}>Logs</button>
            <button class:on={view === "unit"} onclick={() => setView("unit")}>Unit File</button>
          </div>
        </div>

        {#if view === "logs"}
          <div class="log-bar">
            <button class="btn live" class:on={live} onclick={() => (live ? stopLive() : startLive())} title="Follow new lines as they are written (journalctl -f)">
              <span class="live-dot"></span>{live ? "Live" : "Go Live"}
            </button>
            <select class="field small" bind:value={since} onchange={loadLogs} aria-label="Time range">
              <option value="15m">Last 15 minutes</option>
              <option value="1h">Last hour</option>
              <option value="today">Today</option>
              <option value="boot">Since boot</option>
              <option value="all">All time</option>
            </select>
            <select class="field small" bind:value={lineCount} onchange={loadLogs} aria-label="Lines">
              <option value={200}>200 lines</option>
              <option value={500}>500 lines</option>
              <option value={2000}>2,000 lines</option>
              <option value={10000}>10,000 lines</option>
            </select>
            <div class="log-search">
              <Icon name="search" size={12} />
              <input bind:value={logQuery} placeholder="Search logs" spellcheck="false"
                onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); jump(e.shiftKey ? -1 : 1); } }} />
              {#if needle}
                <span class="count">{hits.length ? `${hitIndex + 1}/${hits.length}` : "0"}</span>
                <button class="mini" aria-label="Previous match" onclick={() => jump(-1)}><Icon name="chevron-up" size={11} /></button>
                <button class="mini" aria-label="Next match" onclick={() => jump(1)}><Icon name="chevron-down" size={11} /></button>
              {/if}
            </div>
            <label class="check" title="Show only lines that match the search"><input type="checkbox" bind:checked={onlyMatches} /> Matches only</label>
            <label class="check"><input type="checkbox" bind:checked={wrap} /> Wrap</label>
            <div class="grow"></div>
            <button class="icon-btn" title="Copy shown lines" aria-label="Copy logs" onclick={() => navigator.clipboard.writeText(visible.map((v) => v.line).join("\n"))}><Icon name="copy" size={13} /></button>
            <button class="icon-btn" class:spin={loadingLogs} title="Reload logs" aria-label="Reload logs" onclick={loadLogs}><Icon name="refresh" size={13} /></button>
          </div>
          <div class="logs mono" class:wrap bind:this={logBox} onscroll={onLogScroll}>
            {#each visible as { i, line } (i)}
              {@const parts = split(line)}
              <div class="line {level(line)}" class:hit={needle && hits[hitIndex] === i} data-line={i}>{#if parts.time}<span class="time">{parts.time}</span>{/if}<span class="msg">{#each segments(parts.rest) as seg}{#if seg.mark}<mark>{seg.text}</mark>{:else}{seg.text}{/if}{/each}</span></div>
            {:else}
              <p class="empty">{loadingLogs ? "Loading…" : needle && onlyMatches ? "No lines match." : "No log entries in this range."}</p>
            {/each}
          </div>
        {:else}
          <div class="unit-file">
            {#if unitFile}
              {#if unitFile.vendor}
                <p class="note">Defined by a package at <code>{unitFile.path}</code>. Saving writes a copy to <code>{unitFile.savePath}</code>, which takes precedence; delete that copy to go back to the original.</p>
              {/if}
              <textarea class="mono" bind:value={unitText} spellcheck="false" wrap="off" aria-label="Unit file"></textarea>
              <div class="unit-actions">
                <span class="path mono">{unitFile.savePath}</span>
                <div class="grow"></div>
                <label class="check"><input type="checkbox" bind:checked={restartAfter} /> Restart if running</label>
                <button class="btn" disabled={unitText === unitFile.text} onclick={() => (unitText = unitFile!.text)}>Revert</button>
                <button class="btn primary" disabled={savingUnit || unitText === unitFile.text} onclick={saveUnit}>{savingUnit ? "Saving…" : "Save & Reload"}</button>
              </div>
            {:else}
              <p class="empty">Loading…</p>
            {/if}
          </div>
        {/if}
      {/if}
    </section>
  {/if}
</div>

{#if creating}
  <Sheet bind:this={newSheet} title="New Service" width={620} onclose={() => (creating = false)}>
    <div class="new-form">
      <label for="svc-name">Name</label>
      <div class="name-row">
        <!-- svelte-ignore a11y_autofocus -->
        <input id="svc-name" class="field mono" bind:value={newName} placeholder="myapp" autofocus spellcheck="false" />
        <span class="suffix mono">.service</span>
      </div>
      <label for="svc-text">Unit file</label>
      <textarea id="svc-text" class="field mono" bind:value={newText} rows="16" spellcheck="false" wrap="off"></textarea>
      <span></span>
      <div class="checks">
        <label class="check"><input type="checkbox" bind:checked={newEnable} /> Start at boot</label>
        <label class="check"><input type="checkbox" bind:checked={newStart} /> Start now</label>
      </div>
      <span></span>
      <p class="hint">Saved to <code>/etc/systemd/system/{(newName.trim() || "name").replace(/\.service$/, "")}.service</code>, then systemd is reloaded. Needs root or sudo.</p>
    </div>
    {#snippet footer()}
      <div class="grow"></div>
      <button class="btn" onclick={() => newSheet?.close()}>Cancel</button>
      <button class="btn primary" disabled={!/^[A-Za-z0-9@._:-]+$/.test(newName.trim()) || busy === "create"} onclick={create}>{busy === "create" ? "Creating…" : "Create"}</button>
    {/snippet}
  </Sheet>
{/if}

<style>
  .services {
    position: absolute;
    inset: 0;
    display: flex;
    background: var(--bg-window);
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
  .state.quiet {
    color: var(--text-3);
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
  .small {
    font-size: 12px;
  }
  .reason {
    max-width: 460px;
    user-select: text;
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
  .grow {
    flex: 1;
  }

  /* ---- list ---- */
  .list-pane {
    flex: none;
    display: flex;
    flex-direction: column;
    background: var(--bg-chrome);
    box-shadow: inset -0.5px 0 0 var(--separator);
  }
  .search,
  .log-search {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    border-radius: 7px;
    background: var(--control);
    color: var(--text-3);
  }
  .search {
    height: 28px;
    margin: 10px 10px 8px;
  }
  .search input,
  .log-search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: none;
    color: var(--text);
    user-select: text;
  }
  .filters {
    display: flex;
    gap: 4px;
    padding: 0 10px 8px;
    flex-wrap: wrap;
  }
  .chip {
    height: 22px;
    padding: 0 8px;
    border-radius: 11px;
    font-size: 11.5px;
    font-weight: 500;
    color: var(--text-2);
    background: var(--control);
    transition: background 0.12s, color 0.12s;
  }
  .chip span {
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
  .chip.on {
    background: var(--accent);
    color: #fff;
  }
  .chip.on span {
    color: rgba(255, 255, 255, 0.8);
  }
  .chip.alert:not(.on) span {
    color: var(--red);
  }
  .units {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 6px 6px;
  }
  .units:focus-visible {
    outline: none;
  }
  .unit {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 5px 8px;
    border-radius: 7px;
  }
  .unit:hover {
    background: var(--control);
  }
  .unit.selected {
    background: var(--accent);
    color: #fff;
  }
  .unit.selected .desc,
  .unit.selected .tag {
    color: rgba(255, 255, 255, 0.8);
  }
  .good {
    --tone: var(--green);
  }
  .ok {
    --tone: #64d2ff;
  }
  .bad {
    --tone: var(--red);
  }
  .busy {
    --tone: var(--orange);
  }
  .off {
    --tone: var(--text-3);
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex: none;
    background: var(--tone);
  }
  .dot.good {
    box-shadow: 0 0 6px color-mix(in srgb, var(--green) 70%, transparent);
  }
  .unit.selected .dot {
    box-shadow: 0 0 0 1.5px rgba(255, 255, 255, 0.85);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .name,
  .desc {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .name {
    font-weight: 500;
  }
  .desc {
    font-size: 11px;
    color: var(--text-2);
  }
  .tag {
    flex: none;
    font-size: 10px;
    color: var(--text-3);
  }
  .tag.warn {
    color: var(--orange);
  }
  .empty {
    margin: 30px 10px;
    text-align: center;
    color: var(--text-3);
    font-family: var(--font-ui);
  }
  .list-pane footer {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 6px 8px;
    box-shadow: inset 0 0.5px 0 var(--separator);
  }
  .list-pane footer .btn {
    padding: 0 8px;
  }

  /* ---- detail ---- */
  .detail {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .head {
    padding: 14px 18px 10px;
  }
  .title {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: 17px;
    font-weight: 650;
    letter-spacing: -0.01em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pill {
    flex: none;
    padding: 2px 9px;
    border-radius: 10px;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--tone);
    background: color-mix(in srgb, var(--tone) 16%, transparent);
  }
  .description {
    margin: 3px 0 12px;
    color: var(--text-2);
    min-height: 1em;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-left: 8px;
    color: var(--text-2);
  }
  .toggle.disabled {
    opacity: 0.5;
  }
  .switch {
    width: 36px;
    height: 22px;
    flex: none;
    border-radius: 11px;
    background: var(--control-active);
    transition: background 0.25s;
  }
  .switch span {
    display: block;
    width: 18px;
    height: 18px;
    margin: 2px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.35);
    transition: transform 0.28s var(--ease);
  }
  .switch.on {
    background: var(--green);
  }
  .switch.on span {
    transform: translateX(14px);
  }
  .facts {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 1px;
    margin: 0 18px 12px;
    border-radius: 10px;
    overflow: hidden;
    background: var(--separator);
  }
  .facts > div {
    padding: 7px 10px;
    background: var(--bg-elevated);
    min-width: 0;
  }
  .facts .wide {
    grid-column: span 2;
  }
  dt {
    font-size: 10.5px;
    color: var(--text-3);
    margin-bottom: 2px;
  }
  dd {
    margin: 0;
    font-size: 12px;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    user-select: text;
  }
  dd.mono {
    font-size: 11.5px;
  }
  .files {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin: -4px 18px 12px;
    border-radius: 10px;
    overflow: hidden;
    background: var(--separator);
  }
  .file {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 6px 4px 10px;
    background: var(--bg-elevated);
    min-width: 0;
  }
  .kind {
    flex: none;
    width: 110px;
    font-size: 10.5px;
    color: var(--text-3);
  }
  .fpath {
    flex: 1;
    min-width: 0;
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
    user-select: text;
  }
  .mini-btn {
    flex: none;
    height: 22px;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 0 7px;
    border-radius: 6px;
    font-size: 11.5px;
    color: var(--text-2);
    background: var(--control);
    transition: background 0.12s, color 0.12s;
  }
  .mini-btn:hover {
    background: var(--control-active);
    color: var(--text);
  }
  .services > .resizer {
    top: 0;
  }
  .switcher {
    padding: 0 18px 8px;
  }
  .segmented {
    position: relative;
    display: grid;
    grid-template-columns: 1fr 1fr;
    width: 220px;
    height: 26px;
    padding: 2px;
    border-radius: 8px;
    background: var(--control);
  }
  .segmented button {
    position: relative;
    border-radius: 6px;
    color: var(--text-2);
    font-weight: 500;
    font-size: 12px;
    transition: color 0.2s;
  }
  .segmented button.on {
    color: var(--text);
  }
  .thumb {
    position: absolute;
    top: 2px;
    bottom: 2px;
    left: 2px;
    width: calc(50% - 2px);
    border-radius: 6px;
    background: var(--control-active);
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.25);
    transition: transform 0.3s var(--ease);
  }
  .thumb.right {
    transform: translateX(100%);
  }

  /* ---- logs ---- */
  .log-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 12px 8px 18px;
    flex-wrap: wrap;
  }
  .live {
    height: 26px;
    padding: 0 10px;
  }
  .live-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-3);
  }
  .live.on {
    background: color-mix(in srgb, var(--red) 22%, transparent);
    color: var(--red);
  }
  .live.on .live-dot {
    background: var(--red);
    animation: pulse 1.2s ease-in-out infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.3;
    }
  }
  .field.small {
    height: 26px;
    width: auto;
    font-size: 12px;
    padding: 0 6px;
  }
  select.field option {
    background: var(--bg-elevated);
  }
  .log-search {
    height: 26px;
    width: 230px;
  }
  .log-search .count {
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .mini {
    width: 18px;
    height: 18px;
    display: grid;
    place-items: center;
    border-radius: 4px;
    color: var(--text-2);
  }
  .mini:hover {
    background: var(--control-hover);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--text-2);
    white-space: nowrap;
  }
  .check input {
    accent-color: var(--accent);
    margin: 0;
  }
  .log-bar .icon-btn {
    width: 26px;
    height: 26px;
  }
  .spin :global(svg) {
    animation: spin 0.8s linear infinite;
  }
  .logs {
    flex: 1;
    min-height: 0;
    overflow: auto;
    margin: 0 12px 12px 18px;
    padding: 8px 0;
    border-radius: 10px;
    background: var(--bg-chrome);
    font-size: 12px;
    line-height: 1.55;
    user-select: text;
  }
  .line {
    padding: 0 12px;
    white-space: pre;
  }
  .logs.wrap .line {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .line:hover {
    background: var(--control);
  }
  .line.err .msg {
    color: #ff7b72;
  }
  .line.warn .msg {
    color: #e3b341;
  }
  :global(:root[data-theme="light"]) .line.err .msg {
    color: #c9281e;
  }
  :global(:root[data-theme="light"]) .line.warn .msg {
    color: #a16a00;
  }
  .line.hit {
    background: color-mix(in srgb, var(--orange) 18%, transparent);
  }
  .time {
    color: var(--text-3);
    margin-right: 10px;
  }
  mark {
    background: #ffd426;
    color: #000;
    border-radius: 2px;
  }

  /* ---- unit file ---- */
  .unit-file {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 0 12px 12px 18px;
  }
  .note {
    margin: 0;
    padding: 8px 10px;
    border-radius: 8px;
    font-size: 12px;
    line-height: 1.45;
    color: var(--text-2);
    background: color-mix(in srgb, var(--orange) 12%, transparent);
  }
  code {
    font-family: var(--font-mono);
    font-size: 11px;
  }
  .unit-file textarea {
    flex: 1;
    min-height: 0;
    padding: 10px 12px;
    border: 0;
    border-radius: 10px;
    resize: none;
    background: var(--bg-chrome);
    color: var(--text);
    font-size: 12.5px;
    line-height: 1.55;
    white-space: pre;
    user-select: text;
    tab-size: 4;
  }
  .unit-file textarea:focus {
    outline: none;
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 50%, transparent);
  }
  .unit-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .path {
    font-size: 11px;
    color: var(--text-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* ---- new service ---- */
  .new-form {
    display: grid;
    grid-template-columns: 80px 1fr;
    gap: 10px 12px;
    align-items: start;
  }
  .new-form > label {
    text-align: right;
    color: var(--text-2);
    line-height: 28px;
  }
  .name-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .suffix {
    color: var(--text-3);
    font-size: 12px;
  }
  .new-form textarea {
    height: auto;
    padding: 8px 10px;
    font-size: 12px;
    line-height: 1.5;
    resize: vertical;
    white-space: pre;
  }
  .checks {
    display: flex;
    gap: 16px;
  }
  .hint {
    margin: 0;
    font-size: 12px;
    color: var(--text-3);
    line-height: 1.45;
  }
</style>
