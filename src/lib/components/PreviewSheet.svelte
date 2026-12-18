<script lang="ts">
  import { onMount } from "svelte";
  import { api, formatBytes, type Preview } from "../api";
  import { openEditor, ui, type PreviewTarget } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { target }: { target: PreviewTarget } = $props();

  let preview = $state<Preview | null>(null);
  let failure = $state("");
  let closing = $state(false);

  // svelte-ignore state_referenced_locally
  const { entry, side, fsId, profileId } = target;

  onMount(async () => {
    try {
      preview = side === "remote" ? await api.fsPreview(fsId!, entry.path) : await api.localPreview(entry.path);
    } catch (e) {
      failure = String(e).replace(/^SESSION_CLOSED:\s*/, "");
    }
  });

  function close() {
    closing = true;
    setTimeout(() => (ui.preview = null), 160);
  }

  function edit() {
    openEditor({ side, path: entry.path, profileId: side === "remote" ? profileId : null, fsId });
    close();
  }

  function onKeydown(e: KeyboardEvent) {
    // Space toggles Quick Look, as on a Mac.
    if (e.key === " " || e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  }

  const lines = $derived(preview?.kind === "text" ? preview.text.split("\n").length : 0);
</script>

<svelte:window onkeydowncapture={onKeydown} />

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="backdrop" class:closing onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="look" role="dialog" aria-label="Preview of {entry.name}">
    <header>
      <Icon name="eye" size={14} />
      <span class="title">{entry.name}</span>
      <span class="meta">{formatBytes(preview?.size ?? entry.size)}{lines ? ` · ${lines} lines` : ""}</span>
      <button class="btn" onclick={edit}><Icon name="edit" size={12} /> Edit</button>
      <button class="icon-btn" aria-label="Close preview" title="Close (Space)" onclick={close}><Icon name="close" size={12} /></button>
    </header>
    <div class="content">
      {#if failure}
        <p class="msg">{failure}</p>
      {:else if !preview}
        <p class="msg">Loading…</p>
      {:else if preview.kind === "image"}
        <div class="image"><img src={preview.dataUrl} alt={entry.name} /></div>
      {:else if preview.kind === "text"}
        <pre class="mono">{preview.text}</pre>
        {#if preview.truncated}<p class="more">Showing the first 512 KB.</p>{/if}
      {:else if preview.kind === "binary"}
        <p class="msg"><Icon name="file" size={36} /><br />No preview for this kind of file.</p>
      {:else}
        <p class="msg"><Icon name="file" size={36} /><br />This image is too large to preview.</p>
      {/if}
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 110;
    display: grid;
    place-items: center;
    background: var(--backdrop);
    animation: fade 0.18s ease-out;
  }
  .backdrop.closing {
    opacity: 0;
    transition: opacity 0.16s ease-in;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  .look {
    width: min(900px, calc(100vw - 60px));
    height: min(640px, calc(100vh - 60px));
    display: flex;
    flex-direction: column;
    border-radius: 14px;
    overflow: hidden;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    animation: zoom 0.32s var(--ease-pop);
  }
  @keyframes zoom {
    from {
      opacity: 0;
      transform: scale(0.85);
    }
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 42px;
    padding: 0 8px 0 14px;
    color: var(--text-2);
    box-shadow: inset 0 -0.5px 0 var(--separator);
  }
  .title {
    color: var(--text);
    font-weight: 600;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .meta {
    flex: 1;
    font-size: 12px;
    color: var(--text-3);
    white-space: nowrap;
  }
  header .btn {
    height: 26px;
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .content {
    flex: 1;
    min-height: 0;
    overflow: auto;
    background: var(--bg-window);
  }
  pre {
    margin: 0;
    padding: 14px 16px;
    font-size: 12px;
    line-height: 1.55;
    white-space: pre;
    user-select: text;
    tab-size: 4;
  }
  .more {
    margin: 0 16px 14px;
    font-size: 12px;
    color: var(--text-3);
  }
  .image {
    height: 100%;
    display: grid;
    place-items: center;
    padding: 16px;
    background: repeating-conic-gradient(var(--control) 0% 25%, transparent 0% 50%) 50% / 16px 16px;
  }
  img {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
    border-radius: 4px;
  }
  .msg {
    height: 100%;
    margin: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    color: var(--text-3);
    user-select: text;
  }
</style>
