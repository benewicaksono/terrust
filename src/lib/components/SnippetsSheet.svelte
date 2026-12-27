<script lang="ts">
  import { api, type Snippet } from "../api";
  import { confirmDialog, focusedPane, runSnippet, toast, ui } from "../state.svelte";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";

  let sheet = $state<Sheet>();
  let selectedId = $state<string | null>(ui.snippets[0]?.id ?? null);
  let draft = $state<Snippet>(ui.snippets[0] ? { ...ui.snippets[0] } : blank());
  let dirty = $state(!ui.snippets.length);

  function blank(): Snippet {
    return { id: "", name: "", command: "", run: true };
  }

  function pick(s: Snippet) {
    selectedId = s.id;
    draft = { ...s };
    dirty = false;
  }

  function add() {
    selectedId = null;
    draft = blank();
    dirty = true;
  }

  async function save() {
    try {
      const saved = await api.snippetSave(draft);
      selectedId = saved.id;
      draft = { ...saved };
      dirty = false;
    } catch (e) {
      toast(e);
    }
  }

  async function remove() {
    if (!draft.id) return;
    if (!(await confirmDialog({ title: `Delete “${draft.name}”?`, confirm: "Delete", danger: true }))) return;
    await api.snippetDelete(draft.id).catch(toast);
    const next = ui.snippets.find((s) => s.id !== draft.id);
    if (next) pick(next);
    else add();
  }

  function run() {
    runSnippet(draft);
    sheet?.close();
  }

  const canRun = $derived(!!focusedPane()?.sessionId && draft.command.length > 0);
</script>

<Sheet bind:this={sheet} title="Snippets" width={780} onclose={() => (ui.snippetsOpen = false)}>
  <div class="layout">
    <div class="list">
      {#each ui.snippets as s (s.id)}
        <button class="item" class:on={selectedId === s.id} onclick={() => pick(s)}>
          <Icon name="snippet" size={13} /><span>{s.name}</span>
        </button>
      {/each}
      {#if !ui.snippets.length}
        <p class="empty">Save commands you type often and run them in any terminal.</p>
      {/if}
      <button class="add" onclick={add}><Icon name="plus" size={13} /> New Snippet</button>
    </div>

    <div class="edit">
      <label for="sn-name">Name</label>
      <input id="sn-name" class="field" bind:value={draft.name} oninput={() => (dirty = true)} placeholder="e.g. Restart nginx" spellcheck="false" />
      <label for="sn-cmd">Command</label>
      <textarea id="sn-cmd" class="field mono" bind:value={draft.command} oninput={() => (dirty = true)} rows="10"
        placeholder="sudo systemctl restart nginx && sudo systemctl status nginx --no-pager" spellcheck="false"></textarea>
      <label class="check"><input type="checkbox" bind:checked={draft.run} onchange={() => (dirty = true)} /> Press Enter after typing it</label>
      <p class="hint">Run snippets from the terminal’s right-click menu or Quick Open (Ctrl+Shift+P).</p>
    </div>
  </div>

  {#snippet footer()}
    {#if draft.id}
      <button class="btn quiet danger-text" onclick={remove}><Icon name="trash" size={13} /> Delete</button>
    {/if}
    <div class="grow"></div>
    <button class="btn" disabled={!canRun} title={canRun ? "" : "Open a terminal first"} onclick={run}><Icon name="play" size={11} /> Run</button>
    <button class="btn primary" disabled={!dirty || !draft.name.trim() || !draft.command} onclick={save}>Save</button>
  {/snippet}
</Sheet>

<style>
  .layout {
    display: grid;
    grid-template-columns: 210px minmax(0, 1fr);
    gap: 16px;
    min-height: 260px;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 4px;
    border-radius: 10px;
    background: var(--control);
    overflow-y: auto;
    max-height: 340px;
  }
  .item,
  .add {
    display: flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    padding: 0 8px;
    border-radius: 6px;
    text-align: left;
    color: var(--text-2);
    flex: none;
  }
  .item span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
  }
  .item:hover,
  .add:hover {
    background: var(--control-hover);
  }
  .item.on {
    background: var(--accent);
    color: #fff;
  }
  .item.on span {
    color: #fff;
  }
  .add {
    margin-top: auto;
  }
  .empty {
    margin: 8px;
    font-size: 12px;
    color: var(--text-3);
    line-height: 1.45;
  }
  .edit {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .edit > label:not(.check) {
    color: var(--text-2);
    font-size: 12px;
    margin-top: 4px;
  }
  textarea.field {
    height: auto;
    padding: 8px 9px;
    resize: vertical;
    font-size: 12px;
    line-height: 1.5;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 7px;
    margin-top: 4px;
  }
  .check input {
    accent-color: var(--accent);
    margin: 0;
  }
  .hint {
    margin: 4px 0 0;
    font-size: 12px;
    color: var(--text-3);
  }
  .danger-text {
    color: var(--red) !important;
  }
</style>
