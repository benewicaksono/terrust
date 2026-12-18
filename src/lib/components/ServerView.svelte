<script lang="ts">
  import { onDestroy } from "svelte";
  import { Host } from "../host";
  import { openServices, profileById, type ServerTab } from "../state.svelte";
  import Icon from "./Icon.svelte";
  import ServerCron from "./ServerCron.svelte";
  import ServerDocker from "./ServerDocker.svelte";
  import ServerNetwork from "./ServerNetwork.svelte";
  import ServerOverview from "./ServerOverview.svelte";
  import ServerProcesses from "./ServerProcesses.svelte";

  let { tab, active }: { tab: ServerTab; active: boolean } = $props();

  // One connection shared by every section of this tab.
  // svelte-ignore state_referenced_locally
  const host = new Host(tab.profileId);
  let status = $state<"connecting" | "ready" | "error">("connecting");
  let failure = $state("");
  const profile = $derived(profileById(tab.profileId));

  async function connect() {
    status = "connecting";
    try {
      await host.open();
      status = "ready";
    } catch (e) {
      failure = String(e).replace(/^SESSION_CLOSED:\s*/, "");
      status = "error";
    }
  }
  connect();
  onDestroy(() => host.close());

  let visited = $state<string[]>([]);
  $effect(() => {
    if (!visited.includes(tab.view)) visited.push(tab.view);
  });

  const views = [
    { id: "overview", label: "Overview", icon: "gauge" },
    { id: "processes", label: "Processes", icon: "list" },
    { id: "docker", label: "Docker", icon: "box" },
    { id: "network", label: "Ports & Firewall", icon: "shield" },
    { id: "cron", label: "Cron", icon: "clock" },
  ] as const;
</script>

<div class="server">
  <nav class="nav">
    {#each views as v}
      <button class:on={tab.view === v.id} onclick={() => (tab.view = v.id)}>
        <Icon name={v.icon} size={14} /><span>{v.label}</span>
      </button>
    {/each}
    <div class="grow"></div>
    {#if profile}
      <button class="link" onclick={() => openServices(profile)} title="Open the systemd services of this server">
        <Icon name="services" size={14} /><span>Services</span>
      </button>
    {/if}
  </nav>

  <div class="body">
    {#if status === "connecting"}
      <div class="state"><div class="spinner"></div><p>Connecting to {tab.title}…</p></div>
    {:else if status === "error"}
      <div class="state">
        <span class="bad"><Icon name="warning" size={30} /></span>
        <h2>Couldn’t connect to {tab.title}</h2>
        <p class="reason">{failure}</p>
        <button class="btn primary" onclick={connect}>Try Again</button>
      </div>
    {:else}
      <!-- A section stays mounted once opened (keeping edits and scroll);
           hidden ones are told they aren't active, so they stop polling. -->
      {#each views as v (v.id)}
        {#if visited.includes(v.id)}
          <div class="section" class:shown={tab.view === v.id}>
            {#if v.id === "overview"}
              <ServerOverview {host} active={active && tab.view === "overview"} />
            {:else if v.id === "processes"}
              <ServerProcesses {host} active={active && tab.view === "processes"} />
            {:else if v.id === "docker"}
              <ServerDocker {host} active={active && tab.view === "docker"} profileId={tab.profileId} />
            {:else if v.id === "network"}
              <ServerNetwork {host} sshPort={profile?.port ?? 22} />
            {:else}
              <ServerCron {host} login={profile?.username ?? ""} />
            {/if}
          </div>
        {/if}
      {/each}
    {/if}
  </div>
</div>

<style>
  .server {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg-window);
  }
  .nav {
    flex: none;
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 8px 12px;
    box-shadow: inset 0 -0.5px 0 var(--separator);
    overflow-x: auto;
  }
  .nav button {
    height: 28px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 0 11px;
    border-radius: 7px;
    color: var(--text-2);
    font-weight: 500;
    white-space: nowrap;
    transition: background 0.12s, color 0.12s;
  }
  .nav button:hover {
    background: var(--control);
    color: var(--text);
  }
  .nav button.on {
    background: var(--control-active);
    color: var(--text);
  }
  .grow {
    flex: 1;
  }
  .body {
    position: relative;
    flex: 1;
    min-height: 0;
  }
  .section {
    position: absolute;
    inset: 0;
    visibility: hidden;
  }
  .section.shown {
    visibility: visible;
  }
  .state {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 24px;
    text-align: center;
    color: var(--text-2);
  }
  .state h2 {
    margin: 4px 0 0;
    font-size: 15px;
    color: var(--text);
  }
  .state p {
    margin: 0;
  }
  .reason {
    max-width: 460px;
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
