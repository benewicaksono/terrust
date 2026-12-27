<script lang="ts">
  import { onMount } from "svelte";
  import { api, formatBytes, formatDate, type NewJob, type TreeFile } from "../api";
  import { toast, ui } from "../state.svelte";
  import Sheet from "./Sheet.svelte";

  let {
    profileId,
    fsId,
    localDir,
    remoteDir,
    separator,
    onclose,
  }: { profileId: string; fsId: string; localDir: string; remoteDir: string; separator: string; onclose: () => void } = $props();

  type State = "local-only" | "remote-only" | "local-newer" | "remote-newer" | "different" | "same";
  interface Row { rel: string; state: State; local?: TreeFile; remote?: TreeFile }

  let sheet = $state<Sheet>();
  let rows = $state<Row[] | null>(null);
  let error = $state("");
  let chosen = $state<string[]>([]);
  let hideSame = $state(true);

  const LABEL: Record<State, string> = {
    "local-only": "Only on this computer",
    "remote-only": "Only on the server",
    "local-newer": "Newer on this computer",
    "remote-newer": "Newer on the server",
    different: "Different size, same time",
    same: "Identical",
  };
  const TONE: Record<State, string> = {
    "local-only": "tone-info",
    "remote-only": "tone-info",
    "local-newer": "tone-warn",
    "remote-newer": "tone-warn",
    different: "tone-bad",
    same: "tone-off",
  };

  onMount(async () => {
    try {
      const [local, remote] = await Promise.all([api.localTree(localDir), api.fsTree(fsId, remoteDir)]);
      const map = new Map<string, Row>();
      for (const f of local) map.set(f.rel, { rel: f.rel, state: "local-only", local: f });
      for (const f of remote) {
        const row = map.get(f.rel);
        if (!row) {
          map.set(f.rel, { rel: f.rel, state: "remote-only", remote: f });
          continue;
        }
        row.remote = f;
        const l = row.local!;
        // Timestamps within two seconds count as equal (FAT and some servers round them).
        const dt = l.mtime - f.mtime;
        row.state = l.size === f.size && Math.abs(dt) <= 2 ? "same" : dt > 2 ? "local-newer" : dt < -2 ? "remote-newer" : "different";
      }
      rows = [...map.values()].sort((a, b) => a.rel.localeCompare(b.rel));
      chosen = rows.filter((r) => r.state !== "same" && r.state !== "different").map((r) => r.rel);
    } catch (e) {
      error = String(e).replace(/^(Error|SESSION_CLOSED):\s*/, "");
    }
  });

  const shown = $derived((rows ?? []).filter((r) => !hideSame || r.state !== "same"));
  const counts = $derived.by(() => {
    const c: Partial<Record<State, number>> = {};
    for (const r of rows ?? []) c[r.state] = (c[r.state] ?? 0) + 1;
    return c;
  });

  const uploadable = (r: Row) => !!r.local;
  const downloadable = (r: Row) => !!r.remote;
  const selected = $derived((rows ?? []).filter((r) => chosen.includes(r.rel)));
  const toUpload = $derived(selected.filter((r) => uploadable(r) && (r.state === "local-only" || r.state === "local-newer" || r.state === "different")));
  const toDownload = $derived(selected.filter((r) => downloadable(r) && (r.state === "remote-only" || r.state === "remote-newer")));

  const localPath = (rel: string) => localDir.replace(/[\\/]+$/, "") + separator + rel.split("/").join(separator);
  const remotePath = (rel: string) => remoteDir.replace(/\/+$/, "") + "/" + rel;

  async function sync() {
    const jobs: NewJob[] = [
      ...toUpload.map((r) => ({ profileId, direction: "upload" as const, local: localPath(r.rel), remote: remotePath(r.rel), isDir: false })),
      ...toDownload.map((r) => ({ profileId, direction: "download" as const, local: localPath(r.rel), remote: remotePath(r.rel), isDir: false })),
    ];
    if (!jobs.length) return;
    try {
      await api.transferEnqueue(jobs);
      ui.transfersOpen = true;
      toast(`Queued ${toUpload.length} uploads and ${toDownload.length} downloads`, true);
      sheet?.close();
    } catch (e) {
      toast(e);
    }
  }
</script>

<Sheet bind:this={sheet} title="Compare Folders" width={1060} {onclose}>
  <div class="dirs">
    <div><span class="dim">This computer</span><b class="mono" title={localDir}><bdi>{localDir}</bdi></b></div>
    <div><span class="dim">Server</span><b class="mono" title={remoteDir}><bdi>{remoteDir}</bdi></b></div>
  </div>
  {#if error}
    <p class="sv-note warn">{error}</p>
  {:else if !rows}
    <p class="sv-empty">Reading both folders…</p>
  {:else}
    <div class="summary">
      {#each Object.entries(counts) as [state, n]}
        <span class="sv-pill {TONE[state as State]}">{LABEL[state as State]}: {n}</span>
      {/each}
      <div class="grow"></div>
      <label class="check"><input type="checkbox" bind:checked={hideSame} /> Hide identical</label>
    </div>
    <div class="list">
      <table class="sv-table">
        <thead><tr><th></th><th>File</th><th>State</th><th class="num">This computer</th><th class="num">Server</th></tr></thead>
        <tbody>
          {#each shown as r (r.rel)}
            <tr>
              <td><input type="checkbox" bind:group={chosen} value={r.rel} disabled={r.state === "same"} aria-label="Include {r.rel}" /></td>
              <td class="mono rel" title={r.rel}>{r.rel}</td>
              <td><span class="sv-pill {TONE[r.state]}">{LABEL[r.state]}</span></td>
              <td class="num dim">{r.local ? `${formatBytes(r.local.size)} · ${formatDate(r.local.mtime)}` : "—"}</td>
              <td class="num dim">{r.remote ? `${formatBytes(r.remote.size)} · ${formatDate(r.remote.mtime)}` : "—"}</td>
            </tr>
          {:else}
            <tr><td colspan="5" class="sv-empty">Both folders have the same files.</td></tr>
          {/each}
        </tbody>
      </table>
    </div>
    <p class="hint">Selected files are copied in the direction that makes both sides newest. Nothing is deleted on either side. “Different size, same time” files are uploaded when selected.</p>
  {/if}
  {#snippet footer()}
    <span class="dim">{toUpload.length} to upload · {toDownload.length} to download</span>
    <div class="grow"></div>
    <button class="btn" onclick={() => sheet?.close()}>Cancel</button>
    <button class="btn primary" disabled={!toUpload.length && !toDownload.length} onclick={sync}>Sync Selected</button>
  {/snippet}
</Sheet>

<style>
  .dirs {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    margin-bottom: 10px;
  }
  .dirs div {
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 6px 10px;
    border-radius: 8px;
    background: var(--control);
  }
  .dirs b {
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
  }
  .dim {
    color: var(--text-3);
    font-size: 11.5px;
  }
  .summary {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
    margin-bottom: 8px;
  }
  .grow {
    flex: 1;
  }
  .check {
    display: flex;
    gap: 6px;
    align-items: center;
    font-size: 12px;
  }
  .list {
    max-height: 50vh;
    overflow: auto;
    border-radius: 10px;
    box-shadow: inset 0 0 0 0.5px var(--separator);
  }
  .rel {
    max-width: 340px;
    font-size: 11.5px;
  }
  input[type="checkbox"] {
    accent-color: var(--accent);
    margin: 0;
  }
  .hint {
    margin: 10px 0 0;
    font-size: 12px;
    color: var(--text-3);
  }
</style>
