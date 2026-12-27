<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../api";
  import { diffLines, hunks, type Hunk } from "../diff";
  import { ui, type FileRef } from "../state.svelte";
  import Sheet from "./Sheet.svelte";

  let { left, right }: { left: FileRef; right: FileRef } = $props();

  let sheet = $state<Sheet>();
  let result = $state<Hunk[] | null>(null);
  let stats = $state({ add: 0, del: 0 });
  let error = $state("");

  const read = (f: FileRef) => (f.side === "remote" ? api.fsReadText(f.fsId!, f.path) : api.localReadText(f.path)).then((t) => t.text);

  onMount(async () => {
    try {
      const [a, b] = await Promise.all([read(left), read(right)]);
      const lines = diffLines(a, b);
      stats = { add: lines.filter((l) => l.kind === "add").length, del: lines.filter((l) => l.kind === "del").length };
      result = hunks(lines);
    } catch (e) {
      error = String(e).replace(/^(Error|SESSION_CLOSED):\s*/, "");
    }
  });
</script>

<Sheet bind:this={sheet} title="Compare Files" width={1160} onclose={() => (ui.diff = null)}>
  <div class="files">
    <div class="file del"><span>−</span><b title={left.path}><bdi>{left.label}</bdi></b></div>
    <div class="file add"><span>+</span><b title={right.path}><bdi>{right.label}</bdi></b></div>
  </div>
  {#if error}
    <p class="sv-note warn">{error}</p>
  {:else if !result}
    <p class="sv-empty">Comparing…</p>
  {:else if !result.length}
    <p class="sv-empty">The files are identical.</p>
  {:else}
    <p class="summary"><span class="a">+{stats.add}</span> <span class="d">−{stats.del}</span> lines in {result.length} {result.length === 1 ? "place" : "places"}</p>
    <div class="diff mono">
      {#each result as h, i}
        {#if i > 0}<div class="gap">⋯</div>{/if}
        {#each h.lines as l}
          <div class="line {l.kind}">
            <span class="n">{l.a ?? ""}</span><span class="n">{l.b ?? ""}</span>
            <span class="sign">{l.kind === "add" ? "+" : l.kind === "del" ? "−" : " "}</span>
            <span class="t">{l.text}</span>
          </div>
        {/each}
      {/each}
    </div>
  {/if}
  {#snippet footer()}
    <div class="grow"></div>
    <button class="btn primary" onclick={() => sheet?.close()}>Done</button>
  {/snippet}
</Sheet>

<style>
  .files {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin-bottom: 10px;
  }
  .file {
    display: flex;
    gap: 8px;
    padding: 6px 10px;
    border-radius: 8px;
    font-size: 12px;
    min-width: 0;
  }
  .file b {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }
  .file.del {
    background: color-mix(in srgb, var(--red) 12%, transparent);
  }
  .file.add {
    background: color-mix(in srgb, var(--green) 12%, transparent);
  }
  .summary {
    margin: 0 0 8px;
    font-size: 12px;
    color: var(--text-2);
  }
  .a {
    color: var(--green);
    font-weight: 600;
  }
  .d {
    color: var(--red);
    font-weight: 600;
  }
  .diff {
    max-height: 60vh;
    overflow: auto;
    border-radius: 10px;
    background: var(--bg-chrome);
    font-size: 12px;
    line-height: 1.5;
    padding: 6px 0;
    user-select: text;
  }
  .line {
    display: flex;
    white-space: pre;
  }
  .line.add {
    background: color-mix(in srgb, var(--green) 16%, transparent);
  }
  .line.del {
    background: color-mix(in srgb, var(--red) 16%, transparent);
  }
  .n {
    width: 46px;
    flex: none;
    padding-right: 8px;
    text-align: right;
    color: var(--text-3);
    user-select: none;
  }
  .sign {
    width: 16px;
    flex: none;
    color: var(--text-2);
  }
  .gap {
    padding: 2px 0 2px 100px;
    color: var(--text-3);
  }
</style>
