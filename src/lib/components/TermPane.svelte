<script lang="ts">
  import { Channel, invoke } from "@tauri-apps/api/core";
  import { FitAddon } from "@xterm/addon-fit";
  import { SearchAddon } from "@xterm/addon-search";
  import { WebLinksAddon } from "@xterm/addon-web-links";
  import { Terminal, type ITheme } from "@xterm/xterm";
  import { onMount, tick } from "svelte";
  import { api } from "../api";
  import { documentDir, join } from "@tauri-apps/api/path";
  import { save } from "@tauri-apps/plugin-dialog";
  import {
    closePane, openFiles, openServices, profileById, profileLabel, runSnippet, saveSettings, splitPane,
    toast, ui, zoom, type MenuItem, type TermPane, type TermTab,
  } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { tab, pane, active }: { tab: TermTab; pane: TermPane; active: boolean } = $props();

  const focused = $derived(tab.focus === pane.id);
  const split = $derived(tab.panes.length > 1);
  const profile = $derived(profileById(pane.profileId));

  let host: HTMLDivElement;
  let term: Terminal | undefined;
  let fit: FitAddon | undefined;
  let search: SearchAddon | undefined;
  let ready = $state(false);
  let destroyed = false;

  const dark: ITheme = {
    background: "#1c1c1e", foreground: "#e6e6ea", cursor: "#e6e6ea", cursorAccent: "#1c1c1e",
    selectionBackground: "rgba(10,132,255,0.38)",
    black: "#3a3a3c", red: "#ff6961", green: "#3ddc6a", yellow: "#ffd426", blue: "#4a9dff",
    magenta: "#da8fff", cyan: "#70d7ff", white: "#d1d1d6",
    brightBlack: "#8e8e93", brightRed: "#ff8a84", brightGreen: "#7af09a", brightYellow: "#ffe066",
    brightBlue: "#7ab8ff", brightMagenta: "#e7b3ff", brightCyan: "#a3e7ff", brightWhite: "#ffffff",
  };
  const light: ITheme = {
    background: "#ffffff", foreground: "#1d1d1f", cursor: "#1d1d1f", cursorAccent: "#ffffff",
    selectionBackground: "rgba(0,122,255,0.24)",
    black: "#1d1d1f", red: "#c9281e", green: "#1f8a3b", yellow: "#a16a00", blue: "#0058d0",
    magenta: "#a033c9", cyan: "#00788c", white: "#aeaeb2",
    brightBlack: "#6e6e73", brightRed: "#e0392e", brightGreen: "#28a745", brightYellow: "#b88200",
    brightBlue: "#0a6cf0", brightMagenta: "#b84fe0", brightCyan: "#0092a8", brightWhite: "#3a3a3c",
  };

  /** Open (or re-open) the backend session and point its output here. */
  async function start() {
    if (!term) return;
    try {
      if (!pane.sessionId) {
        const id = pane.profileId
          ? await api.termOpenSsh(pane.profileId, term.cols, term.rows, pane.initial ?? null)
          : await api.termOpenLocal(term.cols, term.rows);
        // Closed while it was connecting: don't leave the session running.
        if (destroyed) {
          api.termClose(id);
          return;
        }
        pane.sessionId = id;
        pane.alive = true;
      }
      const sink = new Channel<ArrayBuffer | number[]>();
      sink.onmessage = (chunk) => {
        term?.write(new Uint8Array(chunk as ArrayBuffer));
        // Local shells: run the startup command once they start talking
        // (SSH sessions get it from the backend, which also answers sudo).
        if (pane.initial && pane.sessionId && !pane.profileId) {
          const cmd = pane.initial;
          pane.initial = undefined;
          setTimeout(() => api.termWrite(pane.sessionId!, cmd + "\r").catch(() => {}), 400);
        }
      };
      await invoke("term_attach", { id: pane.sessionId, sink });
      api.termResize(pane.sessionId, term.cols, term.rows);
    } catch (e) {
      pane.alive = false;
      term.write(`\r\n\x1b[31m${String(e)}\x1b[0m\r\n`);
    }
  }

  function reconnect() {
    if (pane.sessionId) api.termClose(pane.sessionId);
    pane.sessionId = null;
    term?.write("\r\n");
    start();
    term?.focus();
  }

  function refit() {
    if (!fit || !host?.offsetWidth || !host.offsetHeight) return;
    try {
      fit.fit();
    } catch {}
  }

  // ---- click to move the cursor ----------------------------------------------
  // Full-screen editors such as nano don't listen to the mouse unless told to.
  // A plain click there is turned into the arrow keys that reach the spot.
  let downAt = { x: 0, y: 0 };
  const settle = () => new Promise((resolve) => setTimeout(resolve, 70));

  function arrows(direction: "A" | "B" | "C" | "D", count: number) {
    if (count <= 0 || !pane.sessionId) return;
    const key = (term!.modes.applicationCursorKeysMode ? "\x1bO" : "\x1b[") + direction;
    api.termWrite(pane.sessionId, key.repeat(count)).catch(() => {});
  }

  async function moveCursorTo(col: number, row: number) {
    const dy = row - term!.buffer.active.cursorY;
    if (dy) {
      arrows(dy > 0 ? "B" : "A", Math.abs(dy));
      await settle();
    }
    // Sideways second, re-reading where the editor actually put the cursor.
    // Two passes absorb tabs and lines shorter than the click.
    for (let pass = 0; pass < 2; pass++) {
      const buffer = term!.buffer.active;
      if (buffer.type !== "alternate" || buffer.cursorY !== row) return;
      const text = buffer.getLine(buffer.viewportY + row)?.translateToString(true) ?? "";
      const dx = Math.min(col, text.length) - buffer.cursorX;
      if (!dx) return;
      arrows(dx > 0 ? "C" : "D", Math.abs(dx));
      await settle();
    }
  }

  function onMouseUp(e: MouseEvent) {
    if (!ui.settings.clickMoves || !term || !pane.alive || e.button !== 0 || e.detail !== 1) return;
    if (e.altKey || e.ctrlKey || e.shiftKey || term.hasSelection()) return;
    if (Math.hypot(e.clientX - downAt.x, e.clientY - downAt.y) > 4) return;
    const buffer = term.buffer.active;
    // Only in full-screen programs that aren't handling the mouse themselves.
    if (buffer.type !== "alternate" || term.modes.mouseTrackingMode !== "none") return;
    // Pagers (less, man) park the cursor on the last row; arrows would scroll them.
    if (buffer.cursorY >= term.rows - 1) return;
    const screen = host.querySelector(".xterm-screen")?.getBoundingClientRect();
    if (!screen) return;
    const col = Math.floor((e.clientX - screen.left) / (screen.width / term.cols));
    const row = Math.floor((e.clientY - screen.top) / (screen.height / term.rows));
    if (col < 0 || row < 0 || col >= term.cols || row >= term.rows) return;
    moveCursorTo(col, row);
  }

  // ---- find -------------------------------------------------------------------

  let finding = $state(false);
  let query = $state("");
  let matches = $state<{ index: number; count: number } | null>(null);
  let findInput = $state<HTMLInputElement>();
  const findOptions = {
    decorations: {
      matchBackground: "#7a5b00",
      activeMatchBackground: "#ff9f0a",
      matchOverviewRuler: "#ffd426",
      activeMatchColorOverviewRuler: "#ff9f0a",
    },
  };

  async function openFind() {
    finding = true;
    const selected = term?.getSelection();
    if (selected && !selected.includes("\n")) query = selected;
    await tick();
    findInput?.focus();
    findInput?.select();
  }

  function closeFind() {
    finding = false;
    search?.clearDecorations();
    matches = null;
    term?.focus();
  }

  function find(back = false) {
    if (!search) return;
    if (!query) {
      search.clearDecorations();
      matches = null;
      return;
    }
    if (back) search.findPrevious(query, findOptions);
    else search.findNext(query, findOptions);
  }

  function onFindKey(e: KeyboardEvent) {
    if (e.key === "Enter") find(e.shiftKey);
    else if (e.key === "Escape") closeFind();
    else return;
    e.preventDefault();
    e.stopPropagation();
  }

  // The window sends "find" to whichever pane is in front and focused.
  function onFindRequest() {
    if (active && focused) openFind();
  }

  onMount(() => {
    let disposed = false;
    let frame = 0;
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(refit);
    });
    window.addEventListener("terrust:find", onFindRequest);

    (async () => {
      // Measure cells with the real font, not the fallback it replaces.
      await document.fonts.load('13px "JetBrains Mono Variable"').catch(() => {});
      if (disposed) return;

      term = new Terminal({
        fontFamily: '"JetBrains Mono Variable", "Cascadia Code", Consolas, monospace',
        fontSize: ui.settings.fontSize,
        lineHeight: 1.22,
        cursorBlink: true,
        cursorStyle: "bar",
        cursorWidth: 2,
        scrollback: 10000,
        allowProposedApi: true,
        theme: ui.dark ? dark : light,
      });
      fit = new FitAddon();
      search = new SearchAddon();
      term.loadAddon(fit);
      term.loadAddon(search);
      term.loadAddon(new WebLinksAddon());
      term.open(host);
      refit();
      search.onDidChangeResults((r) => (matches = r.resultCount ? { index: r.resultIndex, count: r.resultCount } : { index: -1, count: 0 }));

      term.attachCustomKeyEventHandler((e) => {
        if (e.type !== "keydown") return true;
        const key = e.key.toLowerCase();
        // Ctrl+C copies when there is a selection and interrupts otherwise.
        if (e.ctrlKey && key === "c" && (e.shiftKey || term!.hasSelection())) {
          navigator.clipboard.writeText(term!.getSelection());
          term!.clearSelection();
          e.preventDefault();
          return false;
        }
        // Let the webview's paste event through; xterm picks the text up from it.
        if (e.ctrlKey && key === "v") return false;
        if (e.shiftKey && e.key === "Insert") return false;
        // App-level shortcuts are handled by the window.
        if (e.ctrlKey && e.shiftKey && "twpnbojdef".includes(key)) return false;
        if (e.ctrlKey && !e.shiftKey && ["=", "+", "-", "0"].includes(e.key)) return false;
        if (e.ctrlKey && e.key === "Tab") return false;
        return true;
      });

      term.onData((data) => {
        if (!pane.alive) {
          if (data === "\r") reconnect();
          return;
        }
        if (pane.sessionId) api.termWrite(pane.sessionId, data).catch(() => {});
      });
      term.onResize(({ cols, rows }) => {
        if (pane.sessionId && pane.alive) api.termResize(pane.sessionId, cols, rows).catch(() => {});
      });
      term.textarea?.addEventListener("focus", () => (tab.focus = pane.id));

      observer.observe(host);
      ready = true;
      await start();
      if (active && focused) term.focus();
    })();

    return () => {
      disposed = true;
      destroyed = true;
      observer.disconnect();
      cancelAnimationFrame(frame);
      window.removeEventListener("terrust:find", onFindRequest);
      term?.dispose();
    };
  });

  // Typing should land in the focused terminal whenever its tab is in front
  // and nothing is layered over it, including right after a dialog closes.
  const covered = $derived(
    !!ui.sheet || ui.palette || !!ui.menu || ui.dialogs.length > 0 || ui.importOpen ||
      ui.settingsOpen || ui.snippetsOpen || !!ui.preview || !!ui.perms,
  );
  $effect(() => {
    if (active && ready) requestAnimationFrame(refit);
  });
  $effect(() => {
    if (active && focused && ready && !covered && !finding) requestAnimationFrame(() => term?.focus());
  });

  $effect(() => {
    const theme = ui.dark ? dark : light;
    if (ready && term) term.options.theme = theme;
  });

  $effect(() => {
    const size = ui.settings.fontSize;
    if (ready && term && term.options.fontSize !== size) {
      term.options.fontSize = size;
      requestAnimationFrame(refit);
    }
  });

  function onWheel(e: WheelEvent) {
    if (!e.ctrlKey) return;
    e.preventDefault();
    zoom(e.deltaY < 0 ? 1 : -1);
  }

  async function toggleRecording() {
    if (!pane.sessionId) return;
    if (pane.recording) {
      await api.termRecordStop(pane.sessionId).catch(toast);
      toast(`Recording saved to ${pane.recording}`, true);
      pane.recording = null;
      return;
    }
    const stamp = new Date().toISOString().slice(0, 16).replace(/[-:T]/g, "").replace(/^(\d{8})(\d{4})$/, "$1-$2");
    const safe = (profile ? profileLabel(profile) : "local").replace(/[\\/:*?"<>|]+/g, "_");
    const dir = await documentDir().catch(() => "");
    const path = await save({
      title: "Record this session to…",
      defaultPath: dir ? await join(dir, `${safe}-${stamp}.log`) : `${safe}-${stamp}.log`,
      filters: [{ name: "Log", extensions: ["log", "txt"] }],
    });
    if (!path) return;
    try {
      await api.termRecordStart(pane.sessionId, path);
      pane.recording = path;
      toast("Recording — everything shown in this terminal is written to the file", true);
    } catch (e) {
      toast(e);
    }
  }

  function onContextMenu(e: MouseEvent) {
    e.preventDefault();
    e.stopPropagation();
    tab.focus = pane.id;
    const items: MenuItem[] = [
      {
        label: "Copy", icon: "copy", hint: "Ctrl+C", disabled: !term?.hasSelection(),
        action: () => navigator.clipboard.writeText(term!.getSelection()),
      },
      {
        label: "Paste", hint: "Ctrl+V",
        action: () => navigator.clipboard.readText().then((text) => term?.paste(text)).catch(toast),
      },
      { label: "Select All", action: () => term?.selectAll() },
      { label: "Find…", icon: "search", hint: "Ctrl+Shift+F", action: openFind },
      { label: "Clear", action: () => term?.clear() },
      { label: pane.recording ? "Stop Recording" : "Record Session to File…", icon: "record", action: toggleRecording },
      { separator: true },
      { label: "Split Right", icon: "split-right", hint: "Ctrl+Shift+D", action: () => splitPane("row") },
      { label: "Split Down", icon: "split-down", hint: "Ctrl+Shift+E", action: () => splitPane("column") },
    ];
    if (split) items.push({ label: "Close This Terminal", action: () => closePane(tab, pane.id) });
    if (ui.snippets.length) {
      items.push({ separator: true });
      for (const s of ui.snippets.slice(0, 8)) items.push({ label: s.name, icon: "snippet", action: () => runSnippet(s) });
      items.push({ label: "Manage Snippets…", action: () => (ui.snippetsOpen = true) });
    } else {
      items.push({ separator: true }, { label: "New Snippet…", icon: "snippet", action: () => (ui.snippetsOpen = true) });
    }
    items.push(
      { separator: true },
      {
        label: "Click Moves Cursor in Editors",
        icon: ui.settings.clickMoves ? "check" : undefined,
        action: () => saveSettings({ clickMoves: !ui.settings.clickMoves }),
      },
    );
    if (profile)
      items.push(
        { separator: true },
        { label: "Browse Files on This Server", icon: "folder", action: () => openFiles(profile!) },
        { label: "Services on This Server", icon: "services", action: () => openServices(profile!) },
      );
    ui.menu = { x: e.clientX, y: e.clientY, items };
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="wrap" class:split class:dimmed={split && !focused} onmousedowncapture={() => (tab.focus = pane.id)}>
  {#if split}
    <div class="head">
      {#if pane.recording}<span class="rec" title="Recording to {pane.recording}"></span>{/if}
      <Icon name={pane.profileId ? "server" : "terminal"} size={11} />
      <span>{profile ? profileLabel(profile) : "Local"}</span>
      <button class="x" title="Close this terminal" aria-label="Close this terminal" onclick={() => closePane(tab, pane.id)}>
        <Icon name="close" size={9} />
      </button>
    </div>
  {/if}
  {#if pane.recording && !split}<span class="rec floating" title="Recording to {pane.recording}">REC</span>{/if}
  <div class="term" bind:this={host} oncontextmenu={onContextMenu} onwheel={onWheel} role="presentation"
    onmousedown={(e) => (downAt = { x: e.clientX, y: e.clientY })} onmouseup={onMouseUp}></div>

  {#if finding}
    <div class="find">
      <Icon name="search" size={13} />
      <input bind:this={findInput} bind:value={query} placeholder="Find" spellcheck="false"
        oninput={() => find()} onkeydown={onFindKey} />
      <span class="count">
        {#if matches}{matches.count ? `${matches.index + 1} of ${matches.count}` : "Not found"}{/if}
      </span>
      <button class="icon-btn" title="Previous (Shift+Enter)" aria-label="Previous match" onclick={() => find(true)}><Icon name="chevron-up" size={13} /></button>
      <button class="icon-btn" title="Next (Enter)" aria-label="Next match" onclick={() => find()}><Icon name="chevron-down" size={13} /></button>
      <button class="icon-btn" title="Close (Esc)" aria-label="Close find" onclick={closeFind}><Icon name="close" size={11} /></button>
    </div>
  {/if}

  {#if !pane.alive}
    <div class="ended">
      <span>Session ended</span>
      <button class="btn primary" onclick={reconnect}><Icon name="retry" size={13} /> {pane.profileId ? "Reconnect" : "Restart"}</button>
      <button class="btn" onclick={() => closePane(tab, pane.id)}>Close</button>
    </div>
  {/if}
</div>

<style>
  .wrap {
    position: relative;
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg-window);
    min-width: 0;
    min-height: 0;
  }
  /* Panes that don't have the keyboard step back slightly. */
  .wrap.dimmed::after {
    content: "";
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.14);
    pointer-events: none;
    transition: opacity 0.2s;
  }
  :global(:root[data-theme="light"]) .wrap.dimmed::after {
    background: rgba(255, 255, 255, 0.35);
  }
  .head {
    height: 22px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 4px 0 10px;
    font-size: 11px;
    color: var(--text-2);
    background: var(--bg-chrome);
    box-shadow: inset 0 -0.5px 0 var(--separator);
  }
  .head span {
    flex: 1;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .wrap:not(.dimmed) .head {
    color: var(--text);
  }
  .x {
    width: 18px;
    height: 18px;
    display: grid;
    place-items: center;
    border-radius: 4px;
    opacity: 0;
    transition: opacity 0.1s, background 0.1s;
  }
  .head:hover .x {
    opacity: 1;
  }
  .x:hover {
    background: var(--control-active);
  }
  .term {
    flex: 1;
    min-height: 0;
    margin: 10px 4px 8px 14px;
  }
  .split .term {
    margin: 6px 2px 4px 10px;
  }
  .term :global(.xterm) {
    height: 100%;
  }
  .term :global(.xterm-viewport) {
    background: transparent !important;
  }

  .rec {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--red);
    animation: pulse 1.4s ease-in-out infinite;
  }
  .rec.floating {
    position: absolute;
    z-index: 4;
    top: 6px;
    right: 14px;
    width: auto;
    height: auto;
    padding: 1px 6px;
    border-radius: 4px;
    font-size: 10px;
    font-weight: 700;
    color: #fff;
  }
  @keyframes pulse {
    50% {
      opacity: 0.45;
    }
  }
  .find {
    position: absolute;
    z-index: 5;
    top: 8px;
    right: 18px;
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 4px 4px 4px 10px;
    border-radius: 10px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    color: var(--text-3);
    animation: drop 0.22s var(--ease-pop);
  }
  .split .find {
    top: 28px;
  }
  @keyframes drop {
    from {
      opacity: 0;
      transform: translateY(-6px) scale(0.97);
    }
  }
  .find input {
    width: 180px;
    border: 0;
    background: none;
    color: var(--text);
    margin-left: 4px;
    user-select: text;
  }
  .find .count {
    min-width: 64px;
    font-size: 11px;
    text-align: right;
    padding-right: 4px;
    font-variant-numeric: tabular-nums;
  }
  .find .icon-btn {
    width: 24px;
    height: 24px;
  }

  .ended {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 14px;
    background: var(--bg-chrome);
    box-shadow: inset 0 0.5px 0 var(--separator);
    color: var(--text-2);
    animation: slide-up 0.3s var(--ease);
  }
  .ended span {
    flex: 1;
  }
  .ended .btn {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  @keyframes slide-up {
    from {
      transform: translateY(100%);
      opacity: 0;
    }
  }
</style>
