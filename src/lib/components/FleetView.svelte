<script lang="ts">
  import { onDestroy } from "svelte";
  import type { Profile } from "../api";
  import { Host } from "../host";
  import { openServer, openTerminal, profileLabel, toast, ui, type FleetTab } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { tab, active }: { tab: FleetTab; active: boolean } = $props();

  interface Row {
    profile: Profile;
    status: "connecting" | "online" | "offline";
    error: string;
    load: number;
    cores: number;
    mem: number;
    disk: number;
    uptime: string;
    failed: number;
  }

  const members = $derived(
    ui.profiles
      .filter((p) => p.group === tab.project || p.group.startsWith(tab.project + "/"))
      .sort((a, b) => profileLabel(a).localeCompare(profileLabel(b), undefined, { numeric: true })),
  );

  const hosts = new Map<string, Host>();
  let rows = $state<Record<string, Row>>({});

  const PROBE = [
    "cut -d' ' -f1 /proc/loadavg",
    "nproc",
    "awk '/MemTotal/{t=$2}/MemAvailable/{a=$2}END{printf \"%d\", (t-a)*100/t}' /proc/meminfo",
    "df -P / | awk 'NR==2{gsub(\"%\",\"\",$5); print $5}'",
    "uptime -p 2>/dev/null || uptime",
    "systemctl list-units --type=service --state=failed --no-legend --plain 2>/dev/null | wc -l",
  ].join("; echo @@; ");

  function host(p: Profile) {
    if (destroyed) throw new Error("closed");
    let h = hosts.get(p.id);
    if (!h) {
      h = new Host(p.id);
      hosts.set(p.id, h);
    }
    return h;
  }

  async function check(p: Profile) {
    rows[p.id] ??= { profile: p, status: "connecting", error: "", load: 0, cores: 0, mem: 0, disk: 0, uptime: "", failed: 0 };
    try {
      const out = await host(p).ok(PROBE);
      const [load, cores, mem, disk, uptime, failed] = out.split("@@").map((s) => s.trim());
      rows[p.id] = {
        profile: p,
        status: "online",
        error: "",
        load: Number(load),
        cores: Number(cores) || 1,
        mem: Number(mem),
        disk: Number(disk),
        uptime: uptime.replace(/^up /, ""),
        failed: Number(failed) || 0,
      };
    } catch (e) {
      rows[p.id] = { ...rows[p.id], status: "offline", error: String(e).replace(/^(Error|SESSION_CLOSED):\s*/, "") };
      hosts.get(p.id)?.close();
      hosts.delete(p.id);
    }
  }

  /** Check a handful of servers at a time so a big project doesn't open dozens of connections at once. */
  async function checkAll(list = members) {
    const queue = [...list];
    const workers = Array.from({ length: Math.min(6, queue.length) }, async () => {
      while (queue.length && !destroyed) await check(queue.shift()!);
    });
    await Promise.all(workers);
  }

  let started = false;
  $effect(() => {
    if (!started && members.length) {
      started = true;
      checkAll();
    }
  });
  const timer = setInterval(() => {
    if (active && started) checkAll();
  }, 20000);
  let destroyed = false;
  onDestroy(() => {
    destroyed = true;
    clearInterval(timer);
    hosts.forEach((h) => h.close());
  });

  // ---- run a command everywhere ----

  let command = $state("");
  let asRoot = $state(false);
  let chosen = $state<string[]>([]);
  let running = $state(false);
  let results = $state<{ id: string; name: string; code: number | null; out: string; ms: number; open: boolean }[]>([]);

  let touched = $state(false);
  $effect(() => {
    // Everything online is selected until the person changes the selection.
    if (!touched) chosen = members.filter((p) => rows[p.id]?.status === "online").map((p) => p.id);
  });

  async function runAll() {
    const cmd = command.trim();
    if (!cmd || !chosen.length) return;
    running = true;
    const targets = members.filter((p) => chosen.includes(p.id));
    results = targets.map((p) => ({ id: p.id, name: profileLabel(p), code: null, out: "", ms: 0, open: false }));
    await Promise.all(
      targets.map(async (p, i) => {
        const started = performance.now();
        try {
          const r = await host(p).run(`${cmd} 2>&1`, { sudo: asRoot });
          results[i] = { ...results[i], code: r.code, out: r.out, ms: performance.now() - started, open: r.code !== 0 };
        } catch (e) {
          results[i] = { ...results[i], code: -1, out: String(e), ms: performance.now() - started, open: true };
        }
      }),
    );
    running = false;
    const failed = results.filter((r) => r.code !== 0).length;
    toast(failed ? `${failed} of ${results.length} servers reported an error` : `Ran on ${results.length} servers`, !failed);
  }

  const tone = (v: number, warn: number, bad: number) => (v >= bad ? "tone-bad" : v >= warn ? "tone-warn" : "tone-good");
</script>

<div class="sv-page">
  <header class="head">
    <div>
      <h2><Icon name="fleet" size={16} /> {tab.project.replaceAll("/", " › ")}</h2>
      <p>{members.length} servers · refreshed every 20 seconds</p>
    </div>
    <button class="sv-mini" onclick={() => checkAll()}><Icon name="refresh" size={12} /> Refresh</button>
  </header>

  <div class="sv-card tight">
    <table class="sv-table">
      <thead>
        <tr><th></th><th>Server</th><th>Status</th><th class="num">Load</th><th class="num">Memory</th><th class="num">Disk /</th><th class="num">Failed services</th><th>Up</th><th></th></tr>
      </thead>
      <tbody>
        {#each members as p (p.id)}
          {@const r = rows[p.id]}
          <tr>
            <td><input type="checkbox" bind:group={chosen} value={p.id} onchange={() => (touched = true)} aria-label="Include {profileLabel(p)}" /></td>
            <td><b>{profileLabel(p)}</b> <span class="dim">{p.username}@{p.host}</span></td>
            <td>
              {#if !r || r.status === "connecting"}<span class="sv-pill tone-off">checking</span>
              {:else if r.status === "online"}<span class="sv-pill tone-good">online</span>
              {:else}<span class="sv-pill tone-bad" title={r.error}>offline</span>{/if}
            </td>
            {#if r?.status === "online"}
              <td class="num"><span class="sv-pill {tone(r.load / r.cores, 0.8, 1.5)}">{r.load.toFixed(2)}</span></td>
              <td class="num"><span class="sv-pill {tone(r.mem, 80, 92)}">{r.mem}%</span></td>
              <td class="num"><span class="sv-pill {tone(r.disk, 80, 90)}">{r.disk}%</span></td>
              <td class="num">{#if r.failed}<span class="sv-pill tone-bad">{r.failed}</span>{:else}<span class="dim">0</span>{/if}</td>
              <td class="dim">{r.uptime}</td>
            {:else}
              <td colspan="5" class="dim err" title={r?.error}>{r?.error ?? ""}</td>
            {/if}
            <td class="acts">
              <button class="sv-mini" title="Open terminal" aria-label="Open terminal" onclick={() => openTerminal(p)}><Icon name="terminal" size={12} /></button>
              <button class="sv-mini" title="Server dashboard" aria-label="Server dashboard" onclick={() => openServer(p)}><Icon name="gauge" size={12} /></button>
            </td>
          </tr>
        {:else}
          <tr><td colspan="9" class="sv-empty">No servers in this project.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>

  <h3 class="section">Run a command on the selected servers</h3>
  <div class="runner">
    <textarea class="field mono" bind:value={command} rows="3" spellcheck="false" placeholder="e.g. df -h /   ·   apt list --upgradable   ·   systemctl restart myapp"
      onkeydown={(e) => { if (e.key === "Enter" && e.ctrlKey) { e.preventDefault(); runAll(); } }}></textarea>
    <div class="run-bar">
      <label class="check"><input type="checkbox" bind:checked={asRoot} /> Run as root (sudo)</label>
      <span class="dim">{chosen.length} selected · Ctrl+Enter to run</span>
      <div class="grow"></div>
      <button class="btn primary" disabled={running || !command.trim() || !chosen.length} onclick={runAll}>{running ? "Running…" : "Run"}</button>
    </div>
  </div>

  {#each results as r (r.id)}
    <div class="result">
      <button class="result-head" onclick={() => (r.open = !r.open)}>
        <span class="chev" class:open={r.open}><Icon name="chevron-right" size={10} /></span>
        <b>{r.name}</b>
        {#if r.code === null}<span class="sv-pill tone-off">running…</span>
        {:else if r.code === 0}<span class="sv-pill tone-good">ok</span>
        {:else}<span class="sv-pill tone-bad">exit {r.code}</span>{/if}
        <span class="dim">{r.code === null ? "" : `${(r.ms / 1000).toFixed(1)} s`}</span>
        <span class="peek mono">{r.out.split("\n")[0]}</span>
      </button>
      {#if r.open}<pre class="sv-pre">{r.out || "(no output)"}</pre>{/if}
    </div>
  {/each}
</div>

<style>
  .head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    margin-bottom: 12px;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    font-size: 18px;
  }
  .head p {
    margin: 3px 0 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .tight {
    padding: 4px;
  }
  .dim {
    color: var(--text-3);
    font-size: 11.5px;
  }
  .err {
    max-width: 380px;
  }
  .acts {
    text-align: right;
  }
  .acts .sv-mini {
    padding: 0 6px;
  }
  input[type="checkbox"] {
    accent-color: var(--accent);
    margin: 0;
  }
  .section {
    margin: 20px 0 8px;
    font-size: 13px;
  }
  .runner textarea {
    height: auto;
    padding: 8px 10px;
    font-size: 12.5px;
    line-height: 1.5;
    resize: vertical;
  }
  .run-bar {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 8px 0 12px;
  }
  .grow {
    flex: 1;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .result {
    margin-bottom: 6px;
    border-radius: 10px;
    background: var(--bg-elevated);
    box-shadow: inset 0 0 0 0.5px var(--separator);
    overflow: hidden;
  }
  .result-head {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    text-align: left;
  }
  .chev {
    display: grid;
    transition: transform 0.2s var(--ease);
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .peek {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11.5px;
    color: var(--text-2);
  }
  .result .sv-pre {
    margin: 0 10px 10px;
    max-height: 320px;
    overflow: auto;
  }
</style>
