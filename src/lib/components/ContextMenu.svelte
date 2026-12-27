<script lang="ts">
  import { takeFocus } from "../focus";
  import { ui } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let el = $state<HTMLDivElement>();
  let left = $state(ui.menu!.x);
  let top = $state(ui.menu!.y);

  // Keep the menu on screen: flip it back inside when it would overflow.
  $effect(() => {
    if (!el || !ui.menu) return;
    const { offsetWidth: w, offsetHeight: h } = el;
    left = Math.max(6, Math.min(ui.menu.x, innerWidth - w - 6));
    top = Math.max(6, Math.min(ui.menu.y, innerHeight - h - 6));
  });

  function run(action?: () => void) {
    ui.menu = null;
    action?.();
  }

  function onKeydown(e: KeyboardEvent) {
    const items = [...(el?.querySelectorAll<HTMLElement>("button:not(:disabled)") ?? [])];
    const index = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === "ArrowDown") items[(index + 1) % items.length]?.focus();
    else if (e.key === "ArrowUp") items[(index - 1 + items.length) % items.length]?.focus();
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<svelte:window onkeydowncapture={onKeydown} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="scrim" onmousedown={() => (ui.menu = null)} oncontextmenu={(e) => { e.preventDefault(); ui.menu = null; }}></div>
<div class="menu" role="menu" use:takeFocus tabindex="-1" bind:this={el} style:left="{left}px" style:top="{top}px">
  {#each ui.menu?.items ?? [] as item}
    {#if item.separator}
      <div class="rule"></div>
    {:else}
      <button role="menuitem" class:danger={item.danger} disabled={item.disabled} onclick={() => run(item.action)}>
        {#if item.icon}<Icon name={item.icon} size={14} />{/if}
        <span>{item.label}</span>
        {#if item.hint}<kbd>{item.hint}</kbd>{/if}
      </button>
    {/if}
  {/each}
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 400;
  }
  .menu {
    outline: none;
    position: fixed;
    z-index: 401;
    min-width: 200px;
    max-width: 320px;
    padding: 5px;
    border-radius: 9px;
    background: color-mix(in srgb, var(--bg-elevated) 86%, transparent);
    backdrop-filter: blur(28px) saturate(1.6);
    box-shadow: var(--shadow-pop);
    animation: appear 0.12s ease-out;
  }
  @keyframes appear {
    from {
      opacity: 0;
      transform: scale(0.97);
    }
  }
  button {
    width: 100%;
    height: 26px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 10px;
    border-radius: 5px;
    text-align: left;
    white-space: nowrap;
  }
  button span {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  button :global(svg) {
    color: var(--text-2);
  }
  button:hover,
  button:focus-visible {
    outline: none;
    background: var(--accent);
    color: #fff;
  }
  button:hover :global(svg),
  button:hover kbd,
  button:focus-visible :global(svg),
  button:focus-visible kbd {
    color: #fff;
  }
  button.danger:not(:hover):not(:focus-visible),
  button.danger:not(:hover):not(:focus-visible) :global(svg) {
    color: var(--red);
  }
  button:disabled {
    color: var(--text-3);
    pointer-events: none;
  }
  kbd {
    font: inherit;
    font-size: 11px;
    color: var(--text-3);
  }
  .rule {
    height: 0.5px;
    margin: 5px 10px;
    background: var(--separator);
  }
</style>
