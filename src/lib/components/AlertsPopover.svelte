<script lang="ts">
  import { api } from "../api";
  import { openServer, openServices, profileById, ui } from "../state.svelte";
  import Icon from "./Icon.svelte";

  const watched = $derived(ui.profiles.filter((p) => p.watch));

  function onWindowDown(e: MouseEvent) {
    if (!(e.target as HTMLElement).closest(".alerts")) ui.alertsOpen = false;
  }

  function open(profileId: string, kind: string) {
    const p = profileById(profileId);
    if (!p) return;
    ui.alertsOpen = false;
    if (kind === "failed") openServices(p);
    else openServer(p);
  }

  const ago = (t: number) => {
    const s = Date.now() / 1000 - t;
    return s < 90 ? "just now" : s < 5400 ? `${Math.round(s / 60)} min ago` : s < 172800 ? `${Math.round(s / 3600)} h ago` : `${Math.round(s / 86400)} days ago`;
  };
</script>

<svelte:window onmousedown={onWindowDown} />

<div class="popover" role="dialog" aria-label="Server alerts">
  <header>
    <h3>Alerts</h3>
    <div class="grow"></div>
    <button class="btn quiet" onclick={() => api.alertsCheckNow()}>Check Now</button>
  </header>
  <div class="body">
    {#each ui.alerts.issues as issue (issue.profileId + issue.kind + issue.detail)}
      <button class="issue" onclick={() => open(issue.profileId, issue.kind)}>
        <span class="glyph {issue.kind}"><Icon name={issue.kind === "disk" ? "archive" : issue.kind === "failed" ? "services" : "warning"} size={13} /></span>
        <span class="text">
          <b>{issue.profileName}</b>
          <span>{issue.kind === "failed" ? `${issue.detail} failed` : issue.kind === "disk" ? `Disk ${issue.detail} is nearly full` : `Not answering — ${issue.detail}`}</span>
          <span class="dim">{ago(issue.since)}</span>
        </span>
      </button>
    {:else}
      <p class="empty">
        {#if watched.length}
          <Icon name="check" size={18} /><br />All {watched.length} watched {watched.length === 1 ? "server is" : "servers are"} fine.
        {:else}
          No servers are watched yet.<br />Right-click a server → <b>Watch for Problems</b>.
        {/if}
      </p>
    {/each}
  </div>
  {#if watched.length}
    <footer>Checks every {ui.alerts.intervalMinutes} min · disks at {ui.alerts.diskPercent}% · change in Settings</footer>
  {/if}
</div>

<style>
  .popover {
    position: absolute;
    z-index: 60;
    top: calc(100% + 10px);
    right: -2px;
    width: 340px;
    max-height: min(480px, calc(100vh - 80px));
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
    height: 40px;
    padding: 0 6px 0 14px;
    box-shadow: inset 0 -0.5px 0 var(--separator);
  }
  h3 {
    margin: 0;
    font-size: 13px;
  }
  .grow {
    flex: 1;
  }
  header .btn {
    height: 24px;
    padding: 0 9px;
  }
  .body {
    overflow-y: auto;
    padding: 6px;
  }
  .issue {
    width: 100%;
    display: flex;
    gap: 10px;
    padding: 8px;
    border-radius: 8px;
    text-align: left;
  }
  .issue:hover {
    background: var(--control);
  }
  .glyph {
    width: 28px;
    height: 28px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 50%;
    color: var(--red);
    background: color-mix(in srgb, var(--red) 18%, transparent);
  }
  .glyph.disk {
    color: var(--orange);
    background: color-mix(in srgb, var(--orange) 18%, transparent);
  }
  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    font-size: 12px;
  }
  .text span {
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  .dim {
    color: var(--text-3) !important;
    font-size: 11px;
  }
  .empty {
    margin: 22px 12px;
    text-align: center;
    color: var(--text-3);
    line-height: 1.6;
  }
  .empty :global(svg) {
    display: inline-block;
    color: var(--green);
  }
  footer {
    padding: 8px 12px;
    font-size: 11px;
    color: var(--text-3);
    box-shadow: inset 0 0.5px 0 var(--separator);
  }
</style>
