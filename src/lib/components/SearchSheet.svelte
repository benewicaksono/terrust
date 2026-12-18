<script lang="ts">
  import { api } from "../api";
  import { toast } from "../state.svelte";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";

  let {
    fsId,
    dir,
    onreveal,
    onopen,
    onclose,
  }: { fsId: string; dir: string; onreveal: (path: string) => void; onopen: (path: string) => void; onclose: () => void } = $props();

  let sheet = $state<Sheet>();
  let query = $state("");
  let content = $state(false);
  let results = $state<string[] | null>(null);
  let busy = $state(false);

  async function search(e?: Event) {
    e?.preventDefault();
    if (!query.trim()) return;
    busy = true;
    try {
      results = await api.fsSearch(fsId, dir, query.trim(), content);
    } catch (err) {
      toast(err);
    } finally {
      busy = false;
    }
  }

  const rel = (p: string) => (p.startsWith(dir) ? p.slice(dir.length).replace(/^\//, "") : p);
</script>

<Sheet bind:this={sheet} title="Find in {dir}" width={640} {onclose}>
  <form class="bar" onsubmit={search}>
    <div class="sv-search grow">
      <Icon name="search" size={13} />
      <!-- svelte-ignore a11y_autofocus -->
      <input bind:value={query} placeholder={content ? "Text inside files" : "Part of a file or folder name"} spellcheck="false" autofocus />
    </div>
    <div class="seg">
      <button type="button" class:on={!content} onclick={() => (content = false)}>Names</button>
      <button type="button" class:on={content} onclick={() => (content = true)}>Contents</button>
    </div>
    <button class="btn primary" type="submit" disabled={busy || !query.trim()}>{busy ? "Searching…" : "Search"}</button>
  </form>
  {#if results}
    <p class="count">{results.length === 500 ? "First 500 results" : `${results.length} ${results.length === 1 ? "result" : "results"}`} · double-click to open, click to show in the folder</p>
    <div class="results">
      {#each results as path (path)}
        <button class="hit mono" title={path} onclick={() => { onreveal(path); sheet?.close(); }} ondblclick={() => { onopen(path); sheet?.close(); }}>{rel(path)}</button>
      {:else}
        <p class="sv-empty">Nothing found.</p>
      {/each}
    </div>
  {/if}
</Sheet>

<style>
  .bar {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .grow {
    flex: 1;
  }
  .seg {
    display: flex;
    padding: 2px;
    border-radius: 8px;
    background: var(--control);
  }
  .seg button {
    height: 24px;
    padding: 0 10px;
    border-radius: 6px;
    font-size: 12px;
    color: var(--text-2);
  }
  .seg button.on {
    background: var(--control-active);
    color: var(--text);
  }
  .count {
    margin: 10px 0 6px;
    font-size: 12px;
    color: var(--text-3);
  }
  .results {
    max-height: 50vh;
    overflow: auto;
    border-radius: 10px;
    background: var(--control);
    padding: 4px;
  }
  .hit {
    display: block;
    width: 100%;
    padding: 4px 8px;
    border-radius: 5px;
    text-align: left;
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .hit:hover {
    background: var(--accent);
    color: #fff;
  }
</style>
