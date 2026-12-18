<script lang="ts">
  import { tick } from "svelte";
  import { api } from "../api";
  import { confirmDialog, inputDialog, isDirty, profileById, profileLabel, tabOpen, toast, ui, type EditorTab } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { tab, active }: { tab: EditorTab; active: boolean } = $props();

  let area = $state<HTMLTextAreaElement>();
  let gutter = $state<HTMLDivElement>();
  let scrollTop = $state(0);
  let caret = $state({ line: 1, col: 1, selected: 0 });
  let saving = $state(false);
  let loading = $state(false);

  const dirty = $derived(isDirty(tab));
  const profile = $derived(profileById(tab.profileId));
  const lineHeight = $derived(Math.round(ui.settings.fontSize * 1.55));
  const PAD = 10;

  // ---- loading and saving -------------------------------------------------------

  /** A working SFTP session for a server file: the Files tab's if still open, else our own. */
  async function session(fresh = false): Promise<string> {
    if (!fresh && tab.fsId && (await api.fsAlive(tab.fsId))) return tab.fsId;
    if (tab.ownsFs && tab.fsId) api.fsClose(tab.fsId);
    const opened = await api.fsOpen(tab.profileId!, tab.asRoot);
    if (!tabOpen(tab)) {
      api.fsClose(opened.id);
      throw new Error("The tab was closed");
    }
    tab.fsId = opened.id;
    tab.ownsFs = true;
    return opened.id;
  }

  async function onServer<T>(work: (fsId: string) => Promise<T>): Promise<T> {
    try {
      return await work(await session());
    } catch (e) {
      if (!String(e).startsWith("SESSION_CLOSED")) throw e;
      return await work(await session(true));
    }
  }

  async function load() {
    loading = true;
    tab.error = "";
    try {
      const file = tab.side === "remote"
        ? await onServer((id) => api.fsReadText(id, tab.path))
        : await api.localReadText(tab.path);
      tab.eol = file.text.includes("\r\n") ? "\r\n" : "\n";
      const text = file.text.replace(/\r\n/g, "\n");
      tab.saved = text;
      tab.savedEol = tab.eol;
      tab.text = text;
      tab.mtime = file.mtime;
      await tick();
      if (active) area?.focus();
      area?.setSelectionRange(0, 0);
    } catch (e) {
      tab.error = String(e).replace(/^SESSION_CLOSED:\s*/, "");
    } finally {
      loading = false;
    }
  }

  async function save(force = false) {
    if (tab.text === null || saving) return;
    saving = true;
    const text = tab.text;
    const data = tab.eol === "\r\n" ? text.replace(/\n/g, "\r\n") : text;
    const expected = force ? null : tab.mtime;
    try {
      tab.mtime = tab.side === "remote"
        ? await onServer((id) => api.fsWriteText(id, tab.path, data, expected))
        : await api.localWriteText(tab.path, data, expected);
      tab.saved = text;
      tab.savedEol = tab.eol;
      if (tab.systemd && tab.side === "remote") {
        try {
          await onServer((id) => api.fsDaemonReload(id, tab.profileId!));
          toast(`Saved ${tab.title} and reloaded systemd`, true);
        } catch (e) {
          toast(`Saved, but reloading systemd failed: ${e}`);
        }
      }
      window.dispatchEvent(new CustomEvent("terrust:file-saved", { detail: { side: tab.side, path: tab.path, profileId: tab.profileId } }));
    } catch (e) {
      if (String(e).startsWith("FILE_CHANGED")) {
        saving = false;
        const ok = await confirmDialog({
          title: `“${tab.title}” was changed elsewhere`,
          message: "Someone or something modified this file after you opened it. Save anyway and replace their changes?",
          confirm: "Replace",
          danger: true,
        });
        if (ok) await save(true);
        return;
      }
      toast(`Couldn’t save “${tab.title}”: ${String(e).replace(/^SESSION_CLOSED:\s*/, "")}`);
    } finally {
      saving = false;
    }
  }

  async function reload() {
    if (dirty && !(await confirmDialog({ title: "Discard your changes?", message: `Reload “${tab.title}” from ${tab.side === "remote" ? "the server" : "disk"}.`, confirm: "Reload", danger: true }))) return;
    tab.text = null;
    load();
  }

  $effect(() => {
    if (tab.text === null && !loading && !tab.error) load();
  });

  // ---- lines, caret, indentation --------------------------------------------------

  const lineCount = $derived(tab.text === null ? 0 : (tab.text.match(/\n/g)?.length ?? 0) + 1);
  const numbers = $derived(Array.from({ length: lineCount }, (_, i) => i + 1).join("\n"));
  const digits = $derived(String(Math.max(lineCount, 10)).length);

  /** Two or four spaces, or a tab — whatever the file already uses. */
  const indentUnit = $derived.by(() => {
    const text = tab.text ?? "";
    const tabs = (text.match(/^\t/gm) ?? []).length;
    const spaced = text.match(/^ +(?=\S)/gm) ?? [];
    if (tabs > spaced.length) return "\t";
    const smallest = Math.min(...spaced.map((s) => s.length).filter((n) => n >= 2), 4);
    return smallest === 2 || smallest === 3 ? "  " : "    ";
  });

  function updateCaret() {
    if (!area || tab.text === null) return;
    const pos = area.selectionStart;
    const before = tab.text.slice(0, pos);
    const lineStart = before.lastIndexOf("\n") + 1;
    let line = 1;
    for (let i = before.indexOf("\n"); i !== -1; i = before.indexOf("\n", i + 1)) line++;
    caret = { line, col: pos - lineStart + 1, selected: Math.abs(area.selectionEnd - area.selectionStart) };
  }

  function insert(text: string) {
    // execCommand keeps the browser's undo history intact.
    if (!document.execCommand("insertText", false, text)) {
      area!.setRangeText(text, area!.selectionStart, area!.selectionEnd, "end");
      tab.text = area!.value;
    }
  }

  function onKeydown(e: KeyboardEvent) {
    const key = e.key.toLowerCase();
    if (e.ctrlKey && !e.shiftKey && key === "s") {
      e.preventDefault();
      save();
    } else if (e.ctrlKey && !e.shiftKey && key === "f") {
      e.preventDefault();
      openFind();
    } else if (e.ctrlKey && !e.shiftKey && key === "g") {
      e.preventDefault();
      goToLine();
    } else if (e.key === "F3") {
      e.preventDefault();
      if (query) findNext(e.shiftKey);
    } else if (e.key === "Tab" && !e.ctrlKey) {
      e.preventDefault();
      if (e.shiftKey) outdent();
      else insert(indentUnit);
    } else if (e.key === "Enter" && !e.ctrlKey && !e.altKey) {
      // Keep the indentation of the line being split.
      const text = tab.text!;
      const start = text.lastIndexOf("\n", area!.selectionStart - 1) + 1;
      const indent = text.slice(start).match(/^[ \t]*/)![0].slice(0, area!.selectionStart - start);
      e.preventDefault();
      insert("\n" + indent);
    }
  }

  function outdent() {
    const text = tab.text!;
    const start = text.lastIndexOf("\n", area!.selectionStart - 1) + 1;
    const lead = text.slice(start).match(/^(\t| {1,4})/)?.[0];
    if (!lead) return;
    const [s, en] = [area!.selectionStart, area!.selectionEnd];
    area!.setSelectionRange(start, start + lead.length);
    insert("");
    area!.setSelectionRange(Math.max(start, s - lead.length), Math.max(start, en - lead.length));
  }

  function onScroll() {
    scrollTop = area!.scrollTop;
    if (gutter) gutter.scrollTop = area!.scrollTop;
  }

  function revealLine(line: number) {
    if (!area) return;
    const top = (line - 1) * lineHeight;
    if (top < area.scrollTop || top > area.scrollTop + area.clientHeight - lineHeight * 2) {
      area.scrollTop = Math.max(0, top - area.clientHeight / 3);
    }
  }

  function offsetOfLine(line: number): number {
    const text = tab.text ?? "";
    let pos = 0;
    for (let i = 1; i < line; i++) {
      const next = text.indexOf("\n", pos);
      if (next === -1) break;
      pos = next + 1;
    }
    return pos;
  }

  async function goToLine() {
    const answer = await inputDialog({ title: "Go to Line", message: `1 – ${lineCount}`, value: String(caret.line), confirm: "Go", icon: "question" });
    const line = Math.max(1, Math.min(lineCount, parseInt(answer ?? "", 10)));
    if (!line) return;
    const pos = offsetOfLine(line);
    area?.focus();
    area?.setSelectionRange(pos, pos);
    revealLine(line);
    updateCaret();
  }

  // ---- find ---------------------------------------------------------------------

  let finding = $state(false);
  let query = $state("");
  let findInput = $state<HTMLInputElement>();
  let hit = $state<{ index: number; count: number; line: number } | null>(null);

  async function openFind() {
    finding = true;
    const selected = area && tab.text ? tab.text.slice(area.selectionStart, area.selectionEnd) : "";
    if (selected && !selected.includes("\n")) query = selected;
    await tick();
    findInput?.focus();
    findInput?.select();
  }

  function closeFind(focusText = true) {
    finding = false;
    hit = null;
    if (focusText) area?.focus();
  }

  function findNext(back = false) {
    const text = tab.text ?? "";
    if (!query || !area) {
      hit = null;
      return;
    }
    const lower = text.toLowerCase();
    const needle = query.toLowerCase();
    const from = back ? area.selectionStart - 1 : area.selectionEnd;
    let at = back ? lower.lastIndexOf(needle, Math.max(0, from)) : lower.indexOf(needle, from);
    if (at === -1) at = back ? lower.lastIndexOf(needle) : lower.indexOf(needle);
    if (at === -1) {
      hit = { index: 0, count: 0, line: 0 };
      return;
    }
    let count = 0;
    let index = 0;
    for (let i = lower.indexOf(needle); i !== -1; i = lower.indexOf(needle, i + needle.length)) {
      count++;
      if (i === at) index = count;
    }
    area.setSelectionRange(at, at + query.length);
    updateCaret();
    hit = { index, count, line: caret.line };
    revealLine(caret.line);
  }

  function onFindKey(e: KeyboardEvent) {
    if (e.key === "Enter") findNext(e.shiftKey);
    else if (e.key === "Escape") closeFind();
    else return;
    e.preventDefault();
    e.stopPropagation();
  }

  // ---- focus --------------------------------------------------------------------

  const covered = $derived(
    !!ui.sheet || ui.palette || !!ui.menu || ui.dialogs.length > 0 || ui.importOpen ||
      ui.settingsOpen || ui.snippetsOpen || !!ui.preview || !!ui.perms,
  );
  $effect(() => {
    if (active && !covered && !finding && tab.text !== null) requestAnimationFrame(() => area?.focus());
  });

  const where = $derived(tab.side === "remote" ? `${profile ? profileLabel(profile) : "Server"}:${tab.path}` : tab.path);
</script>

<div class="editor" style:--lh="{lineHeight}px" style:--fs="{ui.settings.fontSize}px">
  <header>
    <Icon name={tab.side === "remote" ? "server" : "file"} size={13} />
    <span class="where" title={where}><bdi>{where}</bdi></span>
    {#if tab.side === "remote" && (tab.asRoot || profile?.sudo)}<span class="badge">as {tab.asRoot ? "root" : profile?.sudoUser || "root"}</span>{/if}
    {#if tab.systemd}<span class="badge info">reloads systemd on save</span>{/if}
    <div class="grow"></div>
    <button class="icon-btn" title="Find (Ctrl+F)" aria-label="Find" onclick={openFind}><Icon name="search" size={14} /></button>
    <button class="icon-btn" title="Reload from {tab.side === 'remote' ? 'server' : 'disk'}" aria-label="Reload" onclick={reload}><Icon name="refresh" size={14} /></button>
    <button class="btn primary save" disabled={!dirty || saving || tab.text === null} onclick={() => save()}>
      {saving ? "Saving…" : "Save"}
    </button>
  </header>

  {#if tab.error}
    <div class="state">
      <span class="bad"><Icon name="warning" size={28} /></span>
      <p>{tab.error}</p>
      <button class="btn primary" onclick={load}>Try Again</button>
    </div>
  {:else if tab.text === null}
    <div class="state"><div class="spinner"></div><p>Opening {tab.title}…</p></div>
  {:else}
    <div class="body">
      <div class="gutter" style:width="calc({digits}ch + 22px)">
        <div class="lines" bind:this={gutter}><pre class="numbers">{numbers}</pre></div>
        <div class="current-num" style:top="{PAD + (caret.line - 1) * lineHeight - scrollTop}px">{caret.line}</div>
      </div>
      <div class="text">
        <div class="current" style:top="{PAD + (caret.line - 1) * lineHeight - scrollTop}px"></div>
        {#if hit?.count}
          <div class="found" style:top="{PAD + (hit.line - 1) * lineHeight - scrollTop}px"></div>
        {/if}
        <textarea
          bind:this={area}
          value={tab.text}
          wrap="off"
          spellcheck="false"
          autocapitalize="off"
          aria-label="Contents of {tab.title}"
          oninput={(e) => { tab.text = e.currentTarget.value; updateCaret(); }}
          onkeydown={onKeydown}
          onkeyup={updateCaret}
          onclick={updateCaret}
          onselect={updateCaret}
          onscroll={onScroll}
        ></textarea>
      </div>

      {#if finding}
        <div class="find">
          <Icon name="search" size={13} />
          <input bind:this={findInput} bind:value={query} placeholder="Find" spellcheck="false"
            oninput={() => { if (area) area.setSelectionRange(area.selectionStart, area.selectionStart); findNext(); }}
            onkeydown={onFindKey} />
          <span class="count">{#if hit}{hit.count ? `${hit.index} of ${hit.count}` : "Not found"}{/if}</span>
          <button class="icon-btn" title="Previous (Shift+Enter)" aria-label="Previous match" onclick={() => findNext(true)}><Icon name="chevron-up" size={13} /></button>
          <button class="icon-btn" title="Next (Enter)" aria-label="Next match" onclick={() => findNext()}><Icon name="chevron-down" size={13} /></button>
          <button class="icon-btn" title="Close (Esc)" aria-label="Close find" onclick={() => closeFind()}><Icon name="close" size={11} /></button>
        </div>
      {/if}
    </div>

    <footer>
      <button class="cell" title="Go to line (Ctrl+G)" onclick={goToLine}>Ln {caret.line}, Col {caret.col}{caret.selected ? ` (${caret.selected} selected)` : ""}</button>
      <span class="cell">{lineCount} {lineCount === 1 ? "line" : "lines"}</span>
      <span class="grow"></span>
      <span class="cell">{indentUnit === "\t" ? "Tabs" : `Spaces: ${indentUnit.length}`}</span>
      <span class="cell">UTF-8</span>
      <button class="cell" title="Line endings — click to switch" onclick={() => (tab.eol = tab.eol === "\n" ? "\r\n" : "\n")}>{tab.eol === "\n" ? "LF" : "CRLF"}</button>
      <span class="cell status" class:dirty>{saving ? "Saving…" : dirty ? "Edited" : "Saved"}</span>
    </footer>
  {/if}
</div>

<style>
  .editor {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg-window);
  }
  header {
    height: 36px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px 0 14px;
    color: var(--text-2);
    box-shadow: inset 0 -0.5px 0 var(--separator);
  }
  .where {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    direction: rtl;
    text-align: left;
    font-size: 12px;
  }
  .badge {
    flex: none;
    font-size: 10.5px;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--control-hover);
    color: var(--orange);
  }
  .badge.info {
    color: var(--accent);
  }
  .grow {
    flex: 1;
  }
  .save {
    height: 26px;
    margin-left: 4px;
  }

  .body {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
    font-family: var(--font-mono);
    font-size: var(--fs);
    line-height: var(--lh);
  }
  .gutter {
    position: relative;
    flex: none;
    overflow: hidden;
    background: var(--bg-chrome);
    box-shadow: inset -0.5px 0 0 var(--separator);
  }
  .lines {
    position: absolute;
    inset: 0;
    overflow: hidden;
  }
  .numbers {
    /* Room for the text area's horizontal scrollbar, so both scroll equally far. */
    padding-bottom: 40px !important;
  }
  .numbers,
  .current-num {
    margin: 0;
    padding: 10px 10px 10px 0;
    text-align: right;
    font: inherit;
    color: var(--text-3);
    white-space: pre;
  }
  .current-num {
    position: absolute;
    left: 0;
    right: 0;
    padding: 0 10px 0 0;
    height: var(--lh);
    color: var(--text);
    background: var(--bg-chrome);
    font-weight: 600;
  }
  .text {
    position: relative;
    flex: 1;
    min-width: 0;
    overflow: hidden;
  }
  .current,
  .found {
    position: absolute;
    left: 0;
    right: 0;
    height: var(--lh);
    background: var(--control);
    pointer-events: none;
  }
  .found {
    background: color-mix(in srgb, var(--orange) 22%, transparent);
  }
  textarea {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    padding: 10px 14px;
    border: 0;
    resize: none;
    background: transparent;
    color: var(--text);
    font: inherit;
    line-height: var(--lh);
    white-space: pre;
    overflow: auto;
    tab-size: 4;
    user-select: text;
    cursor: text;
    caret-color: var(--accent);
  }
  textarea:focus {
    outline: none;
  }
  textarea::selection {
    background: color-mix(in srgb, var(--accent) 40%, transparent);
  }

  .find {
    position: absolute;
    z-index: 5;
    top: 8px;
    right: 22px;
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 4px 4px 4px 10px;
    border-radius: 10px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    color: var(--text-3);
    font-family: var(--font-ui);
    font-size: 13px;
    line-height: normal;
    animation: drop 0.22s var(--ease-pop);
  }
  @keyframes drop {
    from {
      opacity: 0;
      transform: translateY(-6px) scale(0.97);
    }
  }
  .find input {
    width: 180px;
    border: 0;
    background: none;
    color: var(--text);
    margin-left: 4px;
    user-select: text;
  }
  .find .count {
    min-width: 64px;
    font-size: 11px;
    text-align: right;
    padding-right: 4px;
    font-variant-numeric: tabular-nums;
  }
  .find .icon-btn {
    width: 24px;
    height: 24px;
  }

  footer {
    height: 24px;
    flex: none;
    display: flex;
    align-items: center;
    padding: 0 6px;
    font-size: 11px;
    color: var(--text-3);
    background: var(--bg-chrome);
    box-shadow: inset 0 0.5px 0 var(--separator);
  }
  .cell {
    padding: 2px 8px;
    border-radius: 4px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  button.cell:hover {
    background: var(--control-hover);
    color: var(--text);
  }
  .status.dirty {
    color: var(--orange);
  }

  .state {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 24px;
    text-align: center;
    color: var(--text-2);
  }
  .state p {
    margin: 0;
    max-width: 480px;
    user-select: text;
  }
  .bad {
    color: var(--orange);
  }
  .spinner {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    border: 2.5px solid var(--control-active);
    border-top-color: var(--text-2);
    animation: spin 0.7s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
