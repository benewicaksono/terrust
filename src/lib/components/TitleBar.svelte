<script lang="ts">
  import { flushSync, tick } from "svelte";
  import { flip } from "svelte/animate";
  import { cubicOut } from "svelte/easing";
  import { api } from "../api";
  import {
    closeTab, isDirty, moveTabToNewWindow, openFiles, openServices, openTerminal, profileById, showMenu, splitPane, tabAlive,
    toggleSidebar, ui, type Tab,
  } from "../state.svelte";
  import Icon from "./Icon.svelte";
  import AlertsPopover from "./AlertsPopover.svelte";
  import TransfersPopover from "./TransfersPopover.svelte";
  import WindowControls from "./WindowControls.svelte";

  const active = $derived(ui.jobs.filter((j) => ["queued", "scanning", "running"].includes(j.status)));
  const paused = $derived(ui.jobs.some((j) => j.status === "paused"));
  const progress = $derived.by(() => {
    const total = active.reduce((sum, j) => sum + j.total, 0);
    return total ? active.reduce((sum, j) => sum + j.done, 0) / total : 0;
  });

  /** Narrowest a tab gets, in px; the same as `.tab`’s min-width. */
  const MIN_TAB = 104;

  // Tabs open and close by growing from / collapsing to nothing, like Safari's.
  function grow(node: HTMLElement) {
    const width = node.offsetWidth;
    return {
      duration: 260,
      easing: cubicOut,
      css: (t: number) => `min-width:${t * Math.min(width, MIN_TAB)}px;max-width:${t * width}px;opacity:${t};padding-inline:${t * 8}px;`,
    };
  }

  const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

  // Dragging a tab sideways reorders it, as in a browser: the tab follows the
  // pointer and its neighbours slide out of the way once it passes their middle.
  let drag = $state<{ id: string; el: HTMLElement; startX: number; offset: number; moved: boolean } | null>(null);
  let strip = $state<HTMLElement>();

  // With more tabs than fit, the strip scrolls: by wheel, and by itself to
  // keep the active tab in view.
  $effect(() => {
    ui.tabs.length;
    const id = ui.activeId;
    if (!drag) tick().then(() => reveal(id));
  });

  const reveal = (id: string | null) => strip?.querySelector(`[data-id="${id}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest" });

  function onStripWheel(e: WheelEvent) {
    if (strip && strip.scrollWidth > strip.clientWidth) strip.scrollLeft += Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
  }

  /** Where the pointer is along the strip, counting what is scrolled away. */
  const along = (e: PointerEvent) => e.clientX + (strip?.scrollLeft ?? 0);

  function onTabDown(e: PointerEvent, tab: Tab) {
    if (e.button !== 0) return;
    ui.activeId = tab.id;
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    drag = { id: tab.id, el, startX: along(e), offset: 0, moved: false };
  }

  function onTabMove(e: PointerEvent) {
    if (!drag) return;
    if (!(e.buttons & 1)) {
      drag = null; // the button came up somewhere we didn't hear about
      return;
    }
    if (!drag.moved && Math.abs(along(e) - drag.startX) < 5) return;
    drag.moved = true;
    // Holding a tab at an end of a full strip scrolls it.
    if (strip) {
      const box = strip.getBoundingClientRect();
      if (e.clientX < box.left + 24) strip.scrollLeft -= 12;
      else if (e.clientX > box.right - 24) strip.scrollLeft += 12;
    }
    const { el } = drag;
    const tabEl = (id: string) => el.parentElement?.querySelector<HTMLElement>(`[data-id="${id}"]`);
    // offsetLeft ignores transforms, so sliding neighbours don't confuse the maths.
    const middle = (node: HTMLElement) => node.offsetLeft + node.offsetWidth / 2;
    for (let guard = ui.tabs.length; guard > 0; guard--) {
      const index = ui.tabs.findIndex((t) => t.id === drag!.id);
      if (index < 0) {
        drag = null; // the tab was closed mid-drag
        return;
      }
      const center = middle(el) + along(e) - drag.startX;
      const next = ui.tabs[index + 1] && tabEl(ui.tabs[index + 1].id);
      const prev = ui.tabs[index - 1] && tabEl(ui.tabs[index - 1].id);
      const target = next && center > middle(next) ? index + 1 : prev && center < middle(prev) ? index - 1 : -1;
      if (target < 0) break;
      const before = el.offsetLeft;
      const [moved] = ui.tabs.splice(index, 1);
      ui.tabs.splice(target, 0, moved);
      flushSync();
      // Moving the node in the DOM drops pointer capture; take it back.
      try {
        if (!el.hasPointerCapture(e.pointerId)) el.setPointerCapture(e.pointerId);
      } catch {
        // the pointer is gone; the window listeners still end the drag
      }
      // Keep the tab under the pointer now that its resting place has moved.
      drag.startX += el.offsetLeft - before;
    }
    // Don't let the tab wander past the ends of the strip.
    const first = tabEl(ui.tabs[0].id);
    const last = tabEl(ui.tabs[ui.tabs.length - 1].id);
    const min = first ? first.offsetLeft - el.offsetLeft : 0;
    const max = last ? last.offsetLeft + last.offsetWidth - el.offsetLeft - el.offsetWidth : 0;
    drag.offset = Math.min(max, Math.max(min, along(e) - drag.startX));
  }

  function onTabUp() {
    drag = null;
  }

  // Neighbours glide into their new places; the dragged tab follows the pointer instead.
  function slide(node: HTMLElement, rects: { from: DOMRect; to: DOMRect }) {
    if (drag?.el === node || reduceMotion.matches) return { duration: 0 };
    return flip(node, rects, { duration: 180, easing: cubicOut });
  }

  function tabMenu(e: MouseEvent, tab: Tab) {
    const profile = profileById(tab.profileId);
    showMenu(e, [
      ...(profile
        ? [
            { label: "New Terminal to This Server", icon: "terminal", action: () => openTerminal(profile) },
            { label: "Browse Files on This Server", icon: "folder", action: () => openFiles(profile) },
            { label: "Services on This Server", icon: "services", action: () => openServices(profile) },
            { separator: true },
          ]
        : []),
      ...(tab.kind === "term"
        ? [
            { label: "Split Right", icon: "split-right", hint: "Ctrl+Shift+D", action: () => { ui.activeId = tab.id; splitPane("row"); } },
            { label: "Split Down", icon: "split-down", hint: "Ctrl+Shift+E", action: () => { ui.activeId = tab.id; splitPane("column"); } },
          ]
        : []),
      { label: "Move Tab to New Window", icon: "window", action: () => moveTabToNewWindow(tab.id) },
      { separator: true },
      { label: "Close Tab", action: () => closeTab(tab.id) },
      {
        label: "Close Other Tabs",
        disabled: ui.tabs.length < 2,
        action: () => ui.tabs.filter((t) => t.id !== tab.id).forEach((t) => closeTab(t.id)),
      },
    ]);
  }

  function addMenu(e: MouseEvent) {
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    e.preventDefault();
    ui.menu = {
      x: rect.left,
      y: rect.bottom + 6,
      items: [
        { label: "New Local Terminal", icon: "terminal", hint: "Ctrl+Shift+T", action: () => openTerminal(null) },
        { label: "New Connection…", icon: "server", hint: "Ctrl+Shift+O", action: () => (ui.sheet = { profile: null }) },
        { label: "Import from WinSCP / PuTTY…", icon: "import", hint: "Ctrl+Shift+I", action: () => (ui.importOpen = true) },
        { separator: true },
        { label: "New Window", icon: "window", hint: "Ctrl+Shift+N", action: () => api.windowNew() },
      ],
    };
  }
</script>

<svelte:window onpointermove={onTabMove} onpointerup={onTabUp} onpointercancel={onTabUp} onblur={onTabUp} />

<header class="titlebar" data-tauri-drag-region>
  <button class="icon-btn" aria-label="Toggle sidebar" title="Toggle sidebar (Ctrl+Shift+B)" onclick={toggleSidebar}>
    <Icon name="sidebar" />
  </button>

  <div class="tabs" role="tablist" data-tauri-drag-region bind:this={strip} onwheel={onStripWheel}>
    {#each ui.tabs as tab (tab.id)}
      <div
        class="tab"
        data-id={tab.id}
        class:active={tab.id === ui.activeId}
        class:ended={!tabAlive(tab)}
        class:dirty={isDirty(tab)}
        class:dragging={drag?.id === tab.id && drag.moved}
        style:transform={drag?.id === tab.id && drag.moved ? `translateX(${drag.offset}px)` : null}
        role="tab"
        tabindex="-1"
        aria-selected={tab.id === ui.activeId}
        title={tab.title}
        transition:grow
        onintroend={() => tab.id === ui.activeId && reveal(tab.id)}
        animate:slide
        onpointerdown={(e) => onTabDown(e, tab)}
        onauxclick={(e) => e.button === 1 && closeTab(tab.id)}
        oncontextmenu={(e) => tabMenu(e, tab)}
      >
        <span class="glyph"><Icon name={tab.kind === "files" ? "folder" : tab.kind === "editor" ? "edit" : tab.kind === "services" ? "services" : tab.kind === "server" ? "gauge" : tab.kind === "fleet" ? "fleet" : tab.panes.length > 1 ? "split-right" : "terminal"} size={14} /></span>
        <span class="tab-title">{tab.title}</span>
        <button class="tab-close" aria-label="Close tab" title="Close tab (Ctrl+Shift+W)" onpointerdown={(e) => e.stopPropagation()} onclick={() => closeTab(tab.id)}>
          <span class="x"><Icon name="close" size={10} /></span>
          <span class="dot"></span>
        </button>
      </div>
    {/each}
  </div>

  <button class="icon-btn" aria-label="New tab" title="New tab" onclick={addMenu}>
    <Icon name="plus" />
  </button>

  <div class="spacer" data-tauri-drag-region></div>

  <div class="alerts">
    <button class="icon-btn" class:on={ui.alertsOpen} aria-label="Alerts" title="Server alerts" onclick={() => (ui.alertsOpen = !ui.alertsOpen)}>
      <Icon name="bell" />
      {#if ui.alerts.issues.length}<span class="badge">{ui.alerts.issues.length}</span>{/if}
    </button>
    {#if ui.alertsOpen}
      <AlertsPopover />
    {/if}
  </div>

  <div class="transfers">
    <button
      class="icon-btn"
      class:on={ui.transfersOpen}
      aria-label="Transfers"
      title="Transfers (Ctrl+Shift+J)"
      onclick={() => (ui.transfersOpen = !ui.transfersOpen)}
    >
      <Icon name="transfers" />
      {#if paused && !active.length}
        <span class="paused-dot"></span>
      {/if}
      {#if active.length}
        <svg class="ring" viewBox="0 0 28 28">
          <circle cx="14" cy="14" r="12" class="track" />
          <circle cx="14" cy="14" r="12" class="bar" style:stroke-dashoffset={75.4 * (1 - progress)} />
        </svg>
      {/if}
    </button>
    {#if ui.transfersOpen}
      <TransfersPopover />
    {/if}
  </div>

  <WindowControls />
</header>

<style>
  .titlebar {
    height: var(--titlebar-height);
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 0 0 10px;
    background: var(--surface-chrome);
    box-shadow: inset 0 -0.5px 0 var(--separator);
  }

  .tabs {
    position: relative;
    overflow-x: auto;
    scrollbar-width: none;
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    flex: 0 1 auto;
    height: 100%;
  }
  .spacer {
    flex: 1;
    align-self: stretch;
    min-width: 24px;
  }

  .tab {
    position: relative;
    flex: 1 1 180px;
    min-width: 104px;
    max-width: 200px;
    width: 180px;
    height: 26px;
    display: flex;
    align-items: center;
    gap: 7px;
    padding-inline: 8px;
    border-radius: 7px;
    color: var(--text-2);
    overflow: hidden;
    transition: background 0.14s, color 0.14s;
  }
  .tab:hover {
    background: var(--control);
  }
  .tab.dragging {
    z-index: 1;
    transition: none;
    box-shadow: 0 1px 4px rgb(0 0 0 / 0.18);
  }
  .tab.active {
    background: var(--control-active);
    color: var(--text);
  }
  .tab-title {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }
  .tab.ended .tab-title {
    color: var(--text-3);
  }

  .glyph {
    flex: none;
  }
  /* The close button sits at the right end, shown on the active tab and on hover. */
  .tab-close {
    width: 18px;
    height: 18px;
    flex: none;
    margin-right: -3px;
    border-radius: 5px;
    display: grid;
    place-items: center;
    opacity: 0;
    transition: opacity 0.12s, background 0.12s;
  }
  .tab.active .tab-close,
  .tab:hover .tab-close {
    opacity: 1;
  }
  .tab-close:hover {
    background: var(--control-active);
  }
  .tab-close .x,
  .tab-close .dot {
    grid-area: 1 / 1;
    display: grid;
  }
  .tab-close .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-2);
    display: none;
  }
  /* Unsaved changes show as a dot that turns into × on hover, as on a Mac. */
  .tab.dirty .tab-close {
    opacity: 1;
  }
  .tab.dirty .tab-close .dot {
    display: block;
  }
  .tab.dirty .tab-close .x,
  .tab.dirty:hover .tab-close .dot {
    display: none;
  }
  .tab.dirty:hover .tab-close .x {
    display: grid;
  }

  .transfers,
  .alerts {
    position: relative;
  }
  .badge {
    position: absolute;
    top: 1px;
    right: 0;
    min-width: 15px;
    height: 15px;
    padding: 0 4px;
    border-radius: 8px;
    font-size: 10px;
    font-weight: 700;
    line-height: 15px;
    color: #fff;
    background: var(--red);
  }
  .icon-btn {
    position: relative;
    width: 26px;
    height: 26px;
  }
  .icon-btn.on {
    background: var(--control-active);
    color: var(--text);
  }
  .paused-dot {
    position: absolute;
    top: 3px;
    right: 3px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--orange);
  }
  .ring {
    position: absolute;
    inset: -1px;
    transform: rotate(-90deg);
    fill: none;
    stroke-width: 2;
  }
  .ring .track {
    stroke: var(--control-active);
  }
  .ring .bar {
    stroke: var(--accent);
    stroke-linecap: round;
    stroke-dasharray: 75.4;
    transition: stroke-dashoffset 0.3s linear;
  }
</style>
