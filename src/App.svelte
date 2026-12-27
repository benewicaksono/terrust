<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "./lib/api";
  import {
    activeTab, closeFocused, closeTab, cycleTab, init, newTabLikeCurrent, openTerminal, rememberTabs, splitPane,
    toggleSidebar, ui, zoom,
  } from "./lib/state.svelte";
  import DiffSheet from "./lib/components/DiffSheet.svelte";
  import FleetView from "./lib/components/FleetView.svelte";
  import KeysSheet from "./lib/components/KeysSheet.svelte";
  import LockScreen from "./lib/components/LockScreen.svelte";
  import ServerView from "./lib/components/ServerView.svelte";
  import ConnectionSheet from "./lib/components/ConnectionSheet.svelte";
  import ContextMenu from "./lib/components/ContextMenu.svelte";
  import Dialog from "./lib/components/Dialog.svelte";
  import EditorView from "./lib/components/EditorView.svelte";
  import FilesView from "./lib/components/FilesView.svelte";
  import Icon from "./lib/components/Icon.svelte";
  import Palette from "./lib/components/Palette.svelte";
  import ServicesView from "./lib/components/ServicesView.svelte";
  import Sidebar from "./lib/components/Sidebar.svelte";
  import ImportSheet from "./lib/components/ImportSheet.svelte";
  import PermsSheet from "./lib/components/PermsSheet.svelte";
  import PreviewSheet from "./lib/components/PreviewSheet.svelte";
  import SettingsSheet from "./lib/components/SettingsSheet.svelte";
  import SnippetsSheet from "./lib/components/SnippetsSheet.svelte";
  import TermTabView from "./lib/components/TermTabView.svelte";
  import TitleBar from "./lib/components/TitleBar.svelte";
  import Welcome from "./lib/components/Welcome.svelte";

  import { dragResize, storedNumber } from "./lib/resize";

  let started = $state(false);

  // Lock after a stretch without keyboard or mouse use, when a master password is set.
  let lastActivity = Date.now();
  const touch = () => (lastActivity = Date.now());
  onMount(() => {
    const timer = setInterval(() => {
      const minutes = ui.settings.autoLock;
      if (minutes > 0 && ui.lock.enabled && !ui.lock.locked && Date.now() - lastActivity > minutes * 60000) api.lockNow();
    }, 20000);
    return () => clearInterval(timer);
  });
  let sidebarWidth = $state(storedNumber("sidebarWidth", 244));
  let sizing = $state(false);

  function resizeSidebar(e: PointerEvent) {
    const from = sidebarWidth;
    sizing = true;
    dragResize(
      e,
      "x",
      (d) => (sidebarWidth = Math.round(Math.max(190, Math.min(460, from + d)))),
      () => {
        sizing = false;
        localStorage.setItem("sidebarWidth", String(sidebarWidth));
      },
    );
  }
  onMount(() => {
    init().finally(() => (started = true));
  });

  // Tab contents keep the order they were opened in, so reordering tabs never
  // moves their DOM (which would reset scroll positions and terminal views).
  let paneOrder: string[] = [];
  const panes = $derived.by(() => {
    const open = new Map(ui.tabs.map((t) => [t.id, t]));
    paneOrder = paneOrder.filter((id) => open.has(id));
    for (const id of open.keys()) if (!paneOrder.includes(id)) paneOrder.push(id);
    return paneOrder.map((id) => open.get(id)!);
  });

  // Keep the main window's tab list on disk so the next launch can reopen it.
  $effect(() => {
    if (!started) return;
    JSON.stringify(ui.tabs.map((t) => [t.kind, t.profileId, t.kind === "term" ? t.panes.map((p) => p.profileId).join() + t.split : ""]));
    ui.activeId;
    rememberTabs();
  });

  // App shortcuts all carry Ctrl+Shift so plain Ctrl combinations stay free
  // for the shell (Ctrl+W, Ctrl+T, Ctrl+K and friends mean things there).
  function onKeydownCapture(e: KeyboardEvent) {
    if (e.key === "Escape") {
      if (ui.menu) ui.menu = null;
      else if (ui.palette) ui.palette = false;
      else if (ui.preview) ui.preview = null;
      else if (ui.transfersOpen) ui.transfersOpen = false;
      else return;
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    // While locked or while a dialog or sheet is open, keys belong to it.
    const modal =
      ui.lock.locked || ui.modals > 0 || ui.dialogs.length > 0 || !!ui.sheet || ui.importOpen || ui.settingsOpen ||
      ui.snippetsOpen || ui.keysOpen || !!ui.diff || !!ui.perms || ui.palette;
    if (modal) return;
    if (ui.settings.tabKeys && e.ctrlKey && !e.shiftKey && !e.altKey && (e.code === "KeyT" || e.code === "KeyW")) {
      // Browser-style tab keys (Settings can hand them back to the shell).
      if (e.code === "KeyT") newTabLikeCurrent();
      else {
        const tab = activeTab();
        if (tab) closeTab(tab.id);
      }
    } else if (e.ctrlKey && e.key === "Tab") {
      cycleTab(e.shiftKey ? -1 : 1);
    } else if (e.altKey && !e.ctrlKey && /^[1-9]$/.test(e.key)) {
      const tab = ui.tabs[Number(e.key) - 1];
      if (!tab) return;
      ui.activeId = tab.id;
    } else if (e.ctrlKey && !e.shiftKey && !e.altKey && ["Equal", "Minus", "Digit0", "NumpadAdd", "NumpadSubtract", "Numpad0"].includes(e.code)) {
      zoom(e.code.endsWith("0") ? 0 : e.code === "Minus" || e.code === "NumpadSubtract" ? -1 : 1);
    } else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.code === "Comma") {
      ui.settingsOpen = true;
    } else if (e.ctrlKey && e.shiftKey && !e.altKey) {
      switch (e.code) {
        case "KeyT": openTerminal(null); break;
        case "KeyW": closeFocused(); break;
        case "KeyD": splitPane("row"); break;
        case "KeyE": splitPane("column"); break;
        case "KeyF": window.dispatchEvent(new Event("terrust:find")); break;
        case "KeyI": ui.importOpen = true; break;
        case "KeyP": ui.palette = !ui.palette; break;
        case "KeyN": api.windowNew(); break;
        case "KeyB": toggleSidebar(); break;
        case "KeyO": ui.sheet = { profile: null }; break;
        case "KeyJ": ui.transfersOpen = !ui.transfersOpen; break;
        default: return;
      }
    } else {
      return;
    }
    e.preventDefault();
    e.stopPropagation();
  }

  // Keep the webview's own accelerators (reload, find, print) out of the way.
  function onKeydown(e: KeyboardEvent) {
    if (e.key === "F5" || e.key === "F3" || e.key === "F7") e.preventDefault();
    if (e.ctrlKey && !e.shiftKey && !e.altKey && "rpfgju".includes(e.key.toLowerCase())) e.preventDefault();
  }

  function onContextMenu(e: MouseEvent) {
    const target = e.target as HTMLElement;
    if (!target.closest("input, textarea")) e.preventDefault();
  }
</script>

<svelte:window onpointerdown={touch} onkeydowncapture={(e) => { touch(); onKeydownCapture(e); }} onkeydown={onKeydown} oncontextmenu={onContextMenu} />

<div class="window" class:unfocused={!ui.focused} style:--sidebar-width="{sidebarWidth}px">
  <aside class="sidebar" class:collapsed={!ui.sidebar} class:sizing inert={!ui.sidebar}>
    <Sidebar />
  </aside>
  {#if ui.sidebar}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="resizer" style:left="{sidebarWidth}px" title="Drag to resize · double-click to reset"
      onpointerdown={resizeSidebar} ondblclick={() => { sidebarWidth = 244; localStorage.removeItem("sidebarWidth"); }}></div>
  {/if}

  <section class="main">
    <TitleBar />
    <div class="content">
      {#each panes as tab (tab.id)}
        <div class="pane" class:active={tab.id === ui.activeId} inert={tab.id !== ui.activeId}>
          {#if tab.kind === "term"}
            <TermTabView {tab} active={tab.id === ui.activeId} />
          {:else if tab.kind === "editor"}
            <EditorView {tab} active={tab.id === ui.activeId} />
          {:else if tab.kind === "services"}
            <ServicesView {tab} active={tab.id === ui.activeId} />
          {:else if tab.kind === "server"}
            <ServerView {tab} active={tab.id === ui.activeId} />
          {:else if tab.kind === "fleet"}
            <FleetView {tab} active={tab.id === ui.activeId} />
          {:else}
            <FilesView {tab} active={tab.id === ui.activeId} />
          {/if}
        </div>
      {/each}
      {#if ui.tabs.length === 0}
        <Welcome />
      {/if}
    </div>
  </section>
</div>

{#if ui.drag}
  <div class="drag-ghost" style:left="{ui.drag.x + 14}px" style:top="{ui.drag.y + 10}px">
    <Icon name={ui.drag.entries[0].isDir ? "folder" : "file"} size={14} />
    <span>{ui.drag.entries.length === 1 ? ui.drag.entries[0].name : `${ui.drag.entries.length} items`}</span>
  </div>
{/if}

{#if ui.sheet}
  <ConnectionSheet profile={ui.sheet.profile} group={ui.sheet.group ?? ""} />
{/if}
{#if ui.palette}
  <Palette />
{/if}
{#if ui.keysOpen}
  <KeysSheet />
{/if}
{#if ui.diff}
  <DiffSheet left={ui.diff.left} right={ui.diff.right} />
{/if}
{#if ui.lock.locked}
  <LockScreen />
{/if}
{#if ui.importOpen}
  <ImportSheet />
{/if}
{#if ui.settingsOpen}
  <SettingsSheet />
{/if}
{#if ui.snippetsOpen}
  <SnippetsSheet />
{/if}
{#if ui.preview}
  <PreviewSheet target={ui.preview} />
{/if}
{#if ui.perms}
  <PermsSheet target={ui.perms} />
{/if}
{#each ui.dialogs as dialog (dialog.id)}
  <Dialog spec={dialog} />
{/each}
{#if ui.menu}
  <ContextMenu />
{/if}

<div class="toasts">
  {#each ui.toasts as t (t.id)}
    <div class="toast" class:ok={t.ok}><Icon name={t.ok ? "check" : "warning"} size={14} /><span>{t.text}</span></div>
  {/each}
</div>

<style>
  .window {
    position: relative;
    display: flex;
    height: 100%;
  }

  .sidebar {
    width: var(--sidebar-width);
    flex: none;
    overflow: hidden;
    background: var(--surface-sidebar);
    transition: width 0.32s var(--ease);
  }
  .sidebar.sizing {
    transition: none;
  }
  .sidebar.collapsed {
    width: 0;
  }

  .main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    box-shadow: -0.5px 0 0 var(--separator);
  }

  .content {
    position: relative;
    flex: 1;
    min-height: 0;
    /* Every view sits on this one layer, so it is the only one that tints. */
    background: var(--surface-window);
  }

  /* Inactive tabs stay laid out (so terminals keep their size) but hidden. */
  .pane {
    position: absolute;
    inset: 0;
    visibility: hidden;
    opacity: 0;
  }
  .pane.active {
    visibility: visible;
    opacity: 1;
    transition: opacity 0.16s ease-out;
  }

  .drag-ghost {
    position: fixed;
    z-index: 200;
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 240px;
    padding: 5px 10px;
    border-radius: 8px;
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 500;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
    pointer-events: none;
  }
  .drag-ghost span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .toasts {
    position: fixed;
    z-index: 300;
    right: 16px;
    bottom: 16px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    pointer-events: none;
  }
  .toast {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    max-width: 380px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    color: var(--text);
    user-select: text;
    pointer-events: auto;
    animation: toast-in 0.34s var(--ease);
  }
  .toast.ok :global(svg) {
    color: var(--green) !important;
  }
  .toast :global(svg) {
    color: var(--orange);
    margin-top: 1px;
  }
  @keyframes toast-in {
    from {
      opacity: 0;
      transform: translateY(12px) scale(0.96);
    }
  }
</style>
