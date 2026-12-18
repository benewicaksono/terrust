<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { onMount } from "svelte";
  import { requestClose } from "../state.svelte";

  // Windows-style caption buttons, kept where Windows users expect them.
  const win = getCurrentWindow();
  let maximized = $state(false);

  onMount(() => {
    const sync = () => win.isMaximized().then((m) => (maximized = m)).catch(() => {});
    sync();
    const stop = win.onResized(sync);
    return () => {
      stop.then((off) => off());
    };
  });
</script>

<div class="controls">
  <button aria-label="Minimize" title="Minimize" onclick={() => win.minimize()}>
    <svg viewBox="0 0 10 10"><path d="M0 5h10" /></svg>
  </button>
  <button aria-label={maximized ? "Restore" : "Maximize"} title={maximized ? "Restore" : "Maximize"} onclick={() => win.toggleMaximize()}>
    {#if maximized}
      <svg viewBox="0 0 10 10"><path d="M2.5 2.5V.5h7v7h-2M.5 2.5h7v7h-7z" /></svg>
    {:else}
      <svg viewBox="0 0 10 10"><path d="M.5.5h9v9h-9z" /></svg>
    {/if}
  </button>
  <button class="close" aria-label="Close" title="Close" onclick={requestClose}>
    <svg viewBox="0 0 10 10"><path d="M0 0l10 10M10 0L0 10" /></svg>
  </button>
</div>

<style>
  .controls {
    display: flex;
    align-self: stretch;
    flex: none;
    margin-left: 4px;
  }
  button {
    width: 46px;
    height: 100%;
    display: grid;
    place-items: center;
    color: var(--text);
    transition: background 0.12s, color 0.12s;
  }
  button:hover {
    background: var(--control-hover);
  }
  button:active {
    background: var(--control-active);
  }
  button.close:hover {
    background: #c42b1c;
    color: #fff;
  }
  button.close:active {
    background: #b3271a;
  }
  button:focus-visible {
    outline-offset: -3px;
  }
  svg {
    width: 10px;
    height: 10px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1;
  }
  :global(.window.unfocused) button:not(:hover) {
    color: var(--text-3);
  }
</style>
