<script lang="ts">
  import { api } from "../api";
  import { toast, ui, type PermsTarget } from "../state.svelte";
  import Sheet from "./Sheet.svelte";

  let { target }: { target: PermsTarget } = $props();
  let sheet = $state<Sheet>();

  // svelte-ignore state_referenced_locally
  const entries = target.entries;
  const first = entries[0];
  const many = entries.length > 1;
  const sameMode = entries.every((e) => e.mode === first.mode);

  let mode = $state(sameMode ? first.mode : 0o644);
  let owner = $state(entries.every((e) => e.owner === first.owner) ? first.owner : "");
  let group = $state(entries.every((e) => e.group === first.group) ? first.group : "");
  let changeMode = $state(sameMode);
  let recursive = $state(false);
  let busy = $state(false);

  const hasDir = entries.some((e) => e.isDir);
  const who = [
    { label: "Owner", shift: 6 },
    { label: "Group", shift: 3 },
    { label: "Others", shift: 0 },
  ];
  const what = [
    { label: "Read", bit: 4 },
    { label: "Write", bit: 2 },
    { label: "Execute", bit: 1 },
  ];

  let octal = $state("");
  $effect(() => {
    octal = (mode & 0o7777).toString(8).padStart(4, "0");
  });

  function flip(shift: number, bit: number) {
    mode ^= bit << shift;
    changeMode = true;
  }

  function onOctal(value: string) {
    if (/^[0-7]{3,4}$/.test(value)) {
      mode = parseInt(value, 8);
      changeMode = true;
    }
  }

  async function apply() {
    busy = true;
    try {
      const ownerChanged = !many ? owner !== first.owner : owner !== "";
      const groupChanged = !many ? group !== first.group : group !== "";
      await api.fsSetAttributes(
        target.fsId,
        entries.map((e) => e.path),
        changeMode ? mode : null,
        ownerChanged ? owner : null,
        groupChanged ? group : null,
        recursive,
      );
      target.done();
      sheet?.close();
    } catch (e) {
      toast(e);
    } finally {
      busy = false;
    }
  }
</script>

<Sheet bind:this={sheet} title={many ? `Permissions for ${entries.length} items` : `Permissions for “${first.name}”`} width={430} onclose={() => (ui.perms = null)}>
  <div class="grid">
    <span></span>
    {#each what as w}<span class="col">{w.label}</span>{/each}
    {#each who as row}
      <span class="row">{row.label}</span>
      {#each what as w}
        <label class="cell"><input type="checkbox" checked={(mode & (w.bit << row.shift)) !== 0} onchange={() => flip(row.shift, w.bit)} /></label>
      {/each}
    {/each}
  </div>

  <div class="form">
    <label for="p-octal">Octal</label>
    <input id="p-octal" class="field mono" value={octal} maxlength="4" oninput={(e) => onOctal(e.currentTarget.value)} spellcheck="false" />
    <label for="p-owner">Owner</label>
    <input id="p-owner" class="field mono" bind:value={owner} placeholder={many ? "Unchanged" : ""} spellcheck="false" />
    <label for="p-group">Group</label>
    <input id="p-group" class="field mono" bind:value={group} placeholder={many ? "Unchanged" : ""} spellcheck="false" />
  </div>
  {#if !sameMode}
    <p class="hint">The selected items have different permissions; ticking a box sets them all to what is shown.</p>
  {/if}
  {#if hasDir}
    <label class="check"><input type="checkbox" bind:checked={recursive} /> Apply to everything inside the folder{many ? "s" : ""} too</label>
  {/if}
  <p class="hint">Changing the owner usually needs root — turn on sudo for this connection if it’s refused.</p>

  {#snippet footer()}
    <div class="grow"></div>
    <button class="btn" onclick={() => sheet?.close()}>Cancel</button>
    <button class="btn primary" disabled={busy} onclick={apply}>Apply</button>
  {/snippet}
</Sheet>

<style>
  .grid {
    display: grid;
    grid-template-columns: 70px repeat(3, 1fr);
    gap: 4px;
    align-items: center;
    padding: 10px;
    border-radius: 10px;
    background: var(--control);
  }
  .col {
    text-align: center;
    font-size: 12px;
    color: var(--text-2);
  }
  .row {
    color: var(--text-2);
  }
  .cell {
    display: grid;
    place-items: center;
    height: 28px;
  }
  input[type="checkbox"] {
    accent-color: var(--accent);
    width: 15px;
    height: 15px;
    margin: 0;
  }
  .form {
    display: grid;
    grid-template-columns: 70px 1fr;
    gap: 8px 12px;
    align-items: center;
    margin-top: 14px;
  }
  .form label {
    text-align: right;
    color: var(--text-2);
  }
  .hint {
    margin: 10px 0 0;
    font-size: 12px;
    line-height: 1.45;
    color: var(--text-3);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 7px;
    margin-top: 12px;
  }
</style>
