<script lang="ts">
  import { type TermTab } from "../state.svelte";
  import TermPane from "./TermPane.svelte";

  let { tab, active }: { tab: TermTab; active: boolean } = $props();
  let box: HTMLDivElement;

  /** Drag the divider after pane `index` to share space with its neighbour. */
  function resize(e: PointerEvent, index: number) {
    e.preventDefault();
    const rect = box.getBoundingClientRect();
    const horizontal = tab.split === "row";
    const total = horizontal ? rect.width : rect.height;
    const start = horizontal ? e.clientX : e.clientY;
    const [a, b] = [tab.sizes[index], tab.sizes[index + 1]];
    const min = 0.12;
    const move = (ev: PointerEvent) => {
      const delta = ((horizontal ? ev.clientX : ev.clientY) - start) / total;
      const left = Math.max(min, Math.min(a + b - min, a + delta));
      tab.sizes[index] = left;
      tab.sizes[index + 1] = a + b - left;
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      document.body.style.cursor = "";
    };
    document.body.style.cursor = horizontal ? "col-resize" : "row-resize";
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
</script>

<div class="panes" class:column={tab.split === "column"} bind:this={box}>
  {#each tab.panes as pane, i (pane.id)}
    {#if i > 0}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="gutter" onpointerdown={(e) => resize(e, i - 1)} ondblclick={() => (tab.sizes = tab.panes.map(() => 1 / tab.panes.length))}></div>
    {/if}
    <div class="slot" style:flex-grow={tab.sizes[i] ?? 1}>
      <TermPane {tab} {pane} {active} />
    </div>
  {/each}
</div>

<style>
  .panes {
    position: absolute;
    inset: 0;
    display: flex;
  }
  .panes.column {
    flex-direction: column;
  }
  .slot {
    flex-basis: 0;
    min-width: 0;
    min-height: 0;
    position: relative;
    animation: grow 0.28s var(--ease);
  }
  @keyframes grow {
    from {
      opacity: 0;
    }
  }
  .gutter {
    flex: none;
    width: 1px;
    background: var(--separator);
    cursor: col-resize;
    position: relative;
  }
  .gutter::before {
    content: "";
    position: absolute;
    inset: 0 -4px;
  }
  .column .gutter {
    width: auto;
    height: 1px;
    cursor: row-resize;
  }
  .column .gutter::before {
    inset: -4px 0;
  }
  .gutter:hover {
    background: var(--accent);
  }
</style>
