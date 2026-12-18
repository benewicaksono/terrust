<script lang="ts">
  import { onMount } from "svelte";
  import { api, type ImportCandidate } from "../api";
  import { allProjects, toast, ui } from "../state.svelte";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";

  let sheet = $state<Sheet>();
  let candidates = $state<ImportCandidate[] | null>(null);
  let chosen = $state<string[]>([]);
  let project = $state("");
  let busy = $state(false);

  const sources = [
    { id: "winscp", label: "WinSCP" },
    { id: "putty", label: "PuTTY" },
    { id: "ssh-config", label: "OpenSSH config (~/.ssh/config)" },
  ] as const;

  onMount(async () => {
    try {
      candidates = await api.importScan();
      // Everything not already saved is ticked to start with.
      chosen = candidates.filter((c) => !c.exists).map((c) => c.key);
    } catch (e) {
      toast(e);
      candidates = [];
    }
  });

  function toggleAll(source: string, on: boolean) {
    const keys = candidates!.filter((c) => c.source === source).map((c) => c.key);
    chosen = on ? [...new Set([...chosen, ...keys])] : chosen.filter((k) => !keys.includes(k));
  }

  async function run() {
    busy = true;
    try {
      const count = await api.importApply(chosen, project);
      toast(`Imported ${count} ${count === 1 ? "connection" : "connections"}`, true);
      sheet?.close();
    } catch (e) {
      toast(e);
    } finally {
      busy = false;
    }
  }
</script>

<Sheet bind:this={sheet} title="Import Connections" width={620} onclose={() => (ui.importOpen = false)}>
  {#if candidates === null}
    <div class="loading"><div class="spinner"></div> Looking for saved sessions…</div>
  {:else if candidates.length === 0}
    <p class="note">No saved sessions were found in WinSCP, PuTTY or <code>~/.ssh/config</code> on this computer.</p>
  {:else}
    <p class="note">
      Folders become projects. WinSCP passwords come along unless WinSCP uses a master password;
      PuTTY doesn’t store passwords, so you’ll be asked on first connect.
    </p>
    {#each sources as source}
      {@const items = candidates.filter((c) => c.source === source.id)}
      {#if items.length}
        {@const all = items.every((c) => chosen.includes(c.key))}
        <div class="group">
          <label class="group-head">
            <input type="checkbox" checked={all} onchange={(e) => toggleAll(source.id, e.currentTarget.checked)} />
            <span>{source.label}</span>
            <span class="count">{items.length}</span>
          </label>
          {#each items as c (c.key)}
            <label class="item" class:exists={c.exists}>
              <input type="checkbox" bind:group={chosen} value={c.key} />
              <span class="badge"><Icon name="server" size={12} /></span>
              <span class="text">
                <span class="name">{#if c.group}<span class="path">{c.group.replaceAll("/", " › ")}&nbsp;›&nbsp;</span>{/if}{c.name}</span>
                <span class="sub">{c.username || "?"}@{c.host}{c.port !== 22 ? `:${c.port}` : ""}</span>
              </span>
              <span class="tags">
                {#if c.auth === "key"}<span class="tag"><Icon name="key" size={10} /> key</span>{/if}
                {#if c.hasPassword}<span class="tag"><Icon name="lock" size={10} /> password</span>{/if}
                {#if c.jump}<span class="tag">via {c.jump}</span>{/if}
                {#if c.exists}<span class="tag warn">already saved</span>{/if}
              </span>
            </label>
          {/each}
        </div>
      {/if}
    {/each}

    <div class="into">
      <label for="imp-project">Put into project</label>
      <input id="imp-project" class="field" bind:value={project} placeholder="Optional — leave empty to keep folders at the top" list="imp-projects" spellcheck="false" />
      <datalist id="imp-projects">{#each allProjects() as p}<option value={p}></option>{/each}</datalist>
    </div>
  {/if}

  {#snippet footer()}
    <div class="grow">{#if candidates?.length}<span class="sel">{chosen.length} selected</span>{/if}</div>
    <button class="btn" onclick={() => sheet?.close()}>Cancel</button>
    <button class="btn primary" disabled={!chosen.length || busy} onclick={run}>Import</button>
  {/snippet}
</Sheet>

<style>
  .loading {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 30px 0;
    justify-content: center;
    color: var(--text-2);
  }
  .spinner {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 2px solid var(--control-active);
    border-top-color: var(--text-2);
    animation: spin 0.7s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .note {
    margin: 0 0 12px;
    color: var(--text-2);
    font-size: 12px;
    line-height: 1.5;
  }
  code {
    font-family: var(--font-mono);
    font-size: 11px;
  }
  .group {
    margin-bottom: 12px;
    border-radius: 10px;
    background: var(--control);
    padding: 4px;
  }
  .group-head,
  .item {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 6px 8px;
    border-radius: 7px;
  }
  .group-head {
    font-weight: 600;
  }
  .group-head .count {
    color: var(--text-3);
    font-weight: 500;
  }
  .item:hover {
    background: var(--control-hover);
  }
  .item.exists .text {
    opacity: 0.55;
  }
  input[type="checkbox"] {
    accent-color: var(--accent);
    margin: 0;
    flex: none;
  }
  .badge {
    width: 22px;
    height: 22px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 6px;
    color: #fff;
    background: linear-gradient(180deg, #5e9eff, #0a6cf0);
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .name,
  .sub {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .name {
    font-weight: 500;
  }
  .path {
    color: var(--text-3);
    font-weight: 400;
  }
  .sub {
    font-size: 11px;
    color: var(--text-2);
  }
  .tags {
    display: flex;
    gap: 4px;
    flex: none;
  }
  .tag {
    display: flex;
    align-items: center;
    gap: 3px;
    font-size: 10.5px;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--control-hover);
    color: var(--text-2);
  }
  .tag.warn {
    color: var(--orange);
  }
  .into {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 10px;
    align-items: center;
    margin-top: 6px;
  }
  .into label {
    color: var(--text-2);
  }
  .sel {
    color: var(--text-3);
    font-size: 12px;
  }
</style>
