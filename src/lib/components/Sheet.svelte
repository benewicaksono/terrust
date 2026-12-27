<script lang="ts">
  import { onMount, type Snippet } from "svelte";
  import { takeFocus } from "../focus";
  import { ui } from "../state.svelte";

  // A macOS-style sheet: a panel that pops in over a dimmed window. It shrinks
  // to fit small windows. With a `height` it keeps that size and its content
  // can stretch to fill it (the body is a flex column).
  let {
    title,
    width = 560,
    height,
    onclose,
    children,
    footer,
  }: { title: string; width?: number; height?: number; onclose: () => void; children: Snippet; footer?: Snippet } = $props();

  onMount(() => {
    ui.modals++;
    return () => ui.modals--;
  });

  let closing = $state(false);

  export function close() {
    if (closing) return;
    closing = true;
    setTimeout(onclose, 170);
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      close();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" class:closing onmousedown={(e) => e.target === e.currentTarget && close()} onkeydown={onKeydown}>
  <div class="sheet" use:takeFocus tabindex="-1" role="dialog" aria-modal="true" aria-label={title} style:width="{width}px" style:height={height ? `${height}px` : null}>
    <h2>{title}</h2>
    <div class="body" class:fill={!!height}>{@render children()}</div>
    {#if footer}
      <footer>{@render footer()}</footer>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: grid;
    place-items: center;
    background: var(--backdrop);
    animation: fade 0.2s ease-out;
  }
  .sheet {
    outline: none;
    max-width: calc(100vw - 40px);
    max-height: calc(100vh - 40px);
    display: flex;
    flex-direction: column;
    border-radius: 14px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    animation: sheet-in 0.34s var(--ease-pop);
  }
  .backdrop.closing {
    opacity: 0;
    transition: opacity 0.17s ease-in;
  }
  .backdrop.closing .sheet {
    transform: scale(0.96);
    transition: transform 0.17s ease-in;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes sheet-in {
    from {
      opacity: 0;
      transform: scale(0.92) translateY(10px);
    }
  }
  h2 {
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 18px 22px 6px;
    font-size: 15px;
    font-weight: 650;
  }
  .body {
    min-height: 0;
    overflow-y: auto;
    padding: 10px 22px 18px;
  }
  .body.fill {
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 22px 18px;
    box-shadow: inset 0 0.5px 0 var(--separator);
  }
  footer :global(.grow) {
    flex: 1;
  }
  footer :global(.btn:not(.quiet)) {
    min-width: 76px;
  }
</style>
