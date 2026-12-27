<script lang="ts">
  import { takeFocus } from "../focus";
  import { api } from "../api";
  import { allProjects, openFiles, openFleet, openServer, openServices, openTerminal, profileLabel, runSnippet, setTheme, splitPane, toggleSidebar, ui } from "../state.svelte";
  import Icon from "./Icon.svelte";

  interface Item {
    icon: string;
    label: string;
    sub: string;
    run: () => void;
  }

  let query = $state("");
  let index = $state(0);
  let list = $state<HTMLDivElement>();

  const all = $derived<Item[]>([
    ...ui.profiles.flatMap((p) => [
      { icon: "terminal", label: profileLabel(p), sub: `Terminal · ${p.username}@${p.host}`, run: () => openTerminal(p) },
      { icon: "folder", label: profileLabel(p), sub: `Files · ${p.username}@${p.host}`, run: () => openFiles(p) },
      { icon: "services", label: profileLabel(p), sub: `Services · ${p.username}@${p.host}`, run: () => openServices(p) },
      { icon: "gauge", label: profileLabel(p), sub: `Server dashboard · ${p.username}@${p.host}`, run: () => openServer(p) },
    ]),
    ...ui.snippets.map((s) => ({ icon: "snippet", label: s.name, sub: `Snippet · ${s.command.split("\n")[0]}`, run: () => runSnippet(s) })),
    { icon: "terminal", label: "New Local Terminal", sub: "Ctrl+Shift+T", run: () => openTerminal(null) },
    { icon: "split-right", label: "Split Terminal Right", sub: "Ctrl+Shift+D", run: () => splitPane("row") },
    { icon: "split-down", label: "Split Terminal Down", sub: "Ctrl+Shift+E", run: () => splitPane("column") },
    { icon: "search", label: "Find in Terminal", sub: "Ctrl+Shift+F", run: () => window.dispatchEvent(new Event("terrust:find")) },
    { icon: "snippet", label: "Manage Snippets…", sub: "", run: () => (ui.snippetsOpen = true) },
    ...allProjects().map((project) => ({ icon: "fleet", label: project.replaceAll("/", " › "), sub: "Fleet dashboard", run: () => openFleet(project) })),
    { icon: "key", label: "SSH Keys…", sub: "", run: () => (ui.keysOpen = true) },
    { icon: "bell", label: "Show Alerts", sub: "", run: () => (ui.alertsOpen = true) },
    ...(ui.lock.enabled ? [{ icon: "lock", label: "Lock Terrust", sub: "", run: () => api.lockNow() }] : []),
    { icon: "import", label: "Import from WinSCP / PuTTY / SSH Config…", sub: "Ctrl+Shift+I", run: () => (ui.importOpen = true) },
    { icon: "gear", label: "Settings…", sub: "Ctrl+,", run: () => (ui.settingsOpen = true) },
    { icon: "server", label: "New Connection…", sub: "Ctrl+Shift+O", run: () => (ui.sheet = { profile: null }) },
    { icon: "window", label: "New Window", sub: "Ctrl+Shift+N", run: () => api.windowNew() },
    { icon: "sidebar", label: "Toggle Sidebar", sub: "Ctrl+Shift+B", run: toggleSidebar },
    { icon: "transfers", label: "Show Transfers", sub: "Ctrl+Shift+J", run: () => (ui.transfersOpen = true) },
    { icon: ui.dark ? "sun" : "moon", label: ui.dark ? "Switch to Light Appearance" : "Switch to Dark Appearance", sub: "", run: () => setTheme(ui.dark ? "light" : "dark") },
  ]);

  const results = $derived.by(() => {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    return all.filter((item) => words.every((w) => `${item.label} ${item.sub}`.toLowerCase().includes(w)));
  });

  $effect(() => {
    query;
    index = 0;
  });

  function run(item: Item | undefined) {
    if (!item) return;
    ui.palette = false;
    item.run();
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown") index = Math.min(results.length - 1, index + 1);
    else if (e.key === "ArrowUp") index = Math.max(0, index - 1);
    else if (e.key === "Enter") run(results[index]);
    else return;
    e.preventDefault();
    list?.children[index]?.scrollIntoView({ block: "nearest" });
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onmousedown={(e) => e.target === e.currentTarget && (ui.palette = false)}>
  <div class="palette" use:takeFocus tabindex="-1" role="dialog" aria-label="Quick open">
    <div class="input">
      <Icon name="search" size={16} />
      <!-- svelte-ignore a11y_autofocus -->
      <input bind:value={query} placeholder="Switch to a server or run a command…" autofocus spellcheck="false" onkeydown={onKeydown} />
      <kbd>Esc</kbd>
    </div>
    <div class="results" bind:this={list}>
      {#each results as item, i}
        <button class:on={i === index} onmousemove={() => (index = i)} onclick={() => run(item)}>
          <span class="glyph"><Icon name={item.icon} size={15} /></span>
          <span class="label">{item.label}</span>
          <span class="sub">{item.sub}</span>
        </button>
      {:else}
        <p>No matches</p>
      {/each}
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 120;
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding-top: 14vh;
    background: var(--backdrop);
    animation: fade 0.16s ease-out;
  }
  .palette {
    width: 560px;
    max-width: calc(100vw - 40px);
    border-radius: 14px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    overflow: hidden;
    animation: drop 0.3s var(--ease-pop);
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes drop {
    from {
      opacity: 0;
      transform: scale(0.95) translateY(-10px);
    }
  }
  .input {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 48px;
    padding: 0 14px;
    color: var(--text-3);
    box-shadow: inset 0 -0.5px 0 var(--separator);
  }
  input {
    flex: 1;
    border: 0;
    background: none;
    font-size: 15px;
    color: var(--text);
    user-select: text;
  }
  input::placeholder {
    color: var(--text-3);
  }
  kbd {
    font: inherit;
    font-size: 11px;
    padding: 2px 6px;
    border-radius: 5px;
    background: var(--control);
    color: var(--text-2);
  }
  .results {
    max-height: 340px;
    overflow-y: auto;
    padding: 6px;
  }
  button {
    width: 100%;
    height: 36px;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    border-radius: 8px;
    text-align: left;
  }
  button.on {
    background: var(--accent);
    color: #fff;
  }
  .glyph {
    color: var(--text-2);
  }
  .label {
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sub {
    flex: 1;
    text-align: right;
    font-size: 12px;
    color: var(--text-3);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  button.on .glyph,
  button.on .sub {
    color: rgba(255, 255, 255, 0.8);
  }
  p {
    margin: 22px 0;
    text-align: center;
    color: var(--text-3);
  }
</style>
