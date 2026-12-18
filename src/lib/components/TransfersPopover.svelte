<script lang="ts">
  import { api, formatBytes, formatDuration, type Job } from "../api";
  import { toast, ui } from "../state.svelte";
  import Icon from "./Icon.svelte";

  const jobs = $derived([...ui.jobs].reverse());
  const hasFinished = $derived(ui.jobs.some((j) => ["done", "error", "canceled"].includes(j.status)));
  const anyRunning = $derived(ui.jobs.some(isActive));
  const anyPaused = $derived(ui.jobs.some((j) => j.status === "paused"));

  function isActive(job: Job) {
    return job.status === "queued" || job.status === "scanning" || job.status === "running";
  }

  function detail(job: Job): string {
    switch (job.status) {
      case "queued": return "Waiting…";
      case "scanning": return "Preparing…";
      case "running": {
        const eta = job.speed > 0 ? formatDuration((job.total - job.done) / job.speed) : "";
        const files = job.filesTotal > 1 ? ` · ${job.filesDone}/${job.filesTotal} files` : "";
        return `${formatBytes(job.done)} of ${formatBytes(job.total)} · ${formatBytes(job.speed)}/s${files}${eta ? ` · ${eta}` : ""}`;
      }
      case "done": return `${formatBytes(job.total)}${job.filesTotal > 1 ? ` · ${job.filesTotal} files` : ""} · ${job.direction === "upload" ? "Uploaded" : "Downloaded"}`;
      case "paused": return job.total ? `Paused at ${formatBytes(job.done)} of ${formatBytes(job.total)}` : "Paused";
      case "canceled": return "Canceled";
      case "error": return `${job.error ?? "Failed"}${job.resumable ? " — Try Again continues where it stopped" : ""}`;
    }
  }

  function onWindowDown(e: MouseEvent) {
    if (!(e.target as HTMLElement).closest(".transfers")) ui.transfersOpen = false;
  }
</script>

<svelte:window onmousedown={onWindowDown} />

<div class="popover" role="dialog" aria-label="Transfers">
  <header>
    <h3>Transfers</h3>
    <div class="grow"></div>
    {#if anyRunning}
      <button class="btn quiet" onclick={() => ui.jobs.filter(isActive).forEach((j) => api.transferPause(j.id))}>Pause All</button>
    {:else if anyPaused}
      <button class="btn quiet" onclick={() => ui.jobs.filter((j) => j.status === "paused").forEach((j) => api.transferResume(j.id))}>Resume All</button>
    {/if}
    {#if hasFinished}
      <button class="btn quiet" onclick={() => api.transferClear()}>Clear</button>
    {/if}
  </header>

  <div class="jobs">
    {#each jobs as job (job.id)}
      <div class="job" class:failed={job.status === "error"}>
        <span class="glyph {job.status}">
          {#if job.status === "done"}<Icon name="check" size={14} />
          {:else if job.status === "error"}<Icon name="warning" size={14} />
          {:else if job.status === "paused"}<Icon name="pause" size={13} />
          {:else}<Icon name={job.direction === "upload" ? "arrow-up" : "arrow-down"} size={14} />{/if}
        </span>
        <div class="info">
          <div class="name" title={job.direction === "upload" ? job.remote : job.local}>{job.name}</div>
          {#if isActive(job) || job.status === "paused"}
            <div class="track" class:indeterminate={job.status === "queued" || job.status === "scanning"} class:paused={job.status === "paused"}>
              <div class="fill" style:width="{job.total ? (job.done / job.total) * 100 : 0}%"></div>
            </div>
          {/if}
          <div class="detail" title={job.status === "error" ? job.error : ""}>{detail(job)}</div>
          <div class="where">{job.direction === "upload" ? "to" : "from"} {job.profileName}</div>
        </div>
        {#if isActive(job)}
          <button class="icon-btn" title="Pause" aria-label="Pause transfer" onclick={() => api.transferPause(job.id)}><Icon name="pause" size={12} /></button>
          <button class="icon-btn" title="Cancel" aria-label="Cancel transfer" onclick={() => api.transferCancel(job.id)}><Icon name="close" size={12} /></button>
        {:else if job.status === "paused"}
          <button class="icon-btn" title="Resume" aria-label="Resume transfer" onclick={() => api.transferResume(job.id)}><Icon name="play" size={11} /></button>
          <button class="icon-btn" title="Cancel" aria-label="Cancel transfer" onclick={() => api.transferCancel(job.id)}><Icon name="close" size={12} /></button>
        {:else if job.status === "done"}
          <button class="icon-btn" title="Show in Explorer" aria-label="Show in Explorer"
            onclick={() => api.localReveal(job.local).catch((e) => toast(e))}><Icon name="folder" size={13} /></button>
          <button class="icon-btn" title="Remove from list" aria-label="Remove from list" onclick={() => api.transferRemove(job.id)}><Icon name="close" size={12} /></button>
        {:else}
          <button class="icon-btn" title="Try again" aria-label="Try again" onclick={() => api.transferRetry(job.id)}><Icon name="retry" size={13} /></button>
        {/if}
      </div>
    {:else}
      <p class="empty">No transfers yet.<br />Drag files between the panes of a Files tab to start one.</p>
    {/each}
  </div>
</div>

<style>
  .popover {
    position: absolute;
    z-index: 60;
    top: calc(100% + 10px);
    right: -2px;
    width: 360px;
    max-height: min(520px, calc(100vh - 80px));
    display: flex;
    flex-direction: column;
    border-radius: 12px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    transform-origin: calc(100% - 16px) 0;
    animation: pop 0.24s var(--ease-pop);
  }
  @keyframes pop {
    from {
      opacity: 0;
      transform: scale(0.9) translateY(-6px);
    }
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 40px;
    padding: 0 6px 0 14px;
    box-shadow: inset 0 -0.5px 0 var(--separator);
  }
  h3 {
    margin: 0;
    font-size: 13px;
    font-weight: 650;
  }
  header .btn {
    height: 24px;
    padding: 0 9px;
  }

  .jobs {
    overflow-y: auto;
    padding: 6px;
  }
  .job {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 8px;
    border-radius: 8px;
    transition: background 0.1s;
  }
  .job:hover {
    background: var(--control);
  }
  .glyph {
    width: 28px;
    height: 28px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent);
  }
  .glyph.done {
    background: color-mix(in srgb, var(--green) 20%, transparent);
    color: var(--green);
  }
  .glyph.error {
    background: color-mix(in srgb, var(--red) 20%, transparent);
    color: var(--red);
  }
  .glyph.paused {
    background: color-mix(in srgb, var(--orange) 20%, transparent);
    color: var(--orange);
  }
  .track.paused .fill {
    background: var(--orange);
  }
  .grow {
    flex: 1;
  }
  .glyph.canceled,
  .glyph.queued {
    background: var(--control-hover);
    color: var(--text-2);
  }
  .info {
    flex: 1;
    min-width: 0;
  }
  .name {
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail,
  .where {
    font-size: 11px;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .where {
    color: var(--text-3);
  }
  .failed .detail {
    color: var(--red);
    white-space: normal;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    user-select: text;
  }
  .track {
    height: 4px;
    margin: 6px 0 5px;
    border-radius: 2px;
    background: var(--control-active);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    border-radius: 2px;
    background: var(--accent);
    transition: width 0.2s linear;
  }
  .indeterminate .fill {
    width: 35% !important;
    animation: slide 1.1s ease-in-out infinite;
  }
  @keyframes slide {
    from {
      transform: translateX(-110%);
    }
    to {
      transform: translateX(300%);
    }
  }
  .job .icon-btn {
    width: 24px;
    height: 24px;
  }
  .empty {
    margin: 26px 16px;
    text-align: center;
    color: var(--text-3);
    line-height: 1.5;
  }
</style>
