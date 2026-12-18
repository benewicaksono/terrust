<script lang="ts">
  import { onDestroy } from "svelte";
  import { formatBytes } from "../api";
  import type { Host } from "../host";
  import { confirmDialog, inputDialog, showMenu, toast } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { host, active }: { host: Host; active: boolean } = $props();

  interface Proc { pid: number; user: string; cpu: number; mem: number; rss: number; age: number; name: string; args: string }

  let procs = $state<Proc[]>([]);
  let query = $state("");
  let sortKey = $state<"cpu" | "mem" | "pid" | "age">("cpu");
  let paused = $state(false);
  let selected = $state<number | null>(null);
  let error = $state("");

  let polling = false;
  async function poll() {
    if (polling) return;
    polling = true;
    try {
      const out = await host.ok("ps -eo pid=,user=,pcpu=,pmem=,rss=,etimes=,comm=,args= --sort=-pcpu | head -n 300");
      procs = out
        .split("\n")
        .map((l) => l.trim().split(/\s+/))
        .filter((p) => p.length >= 7)
        .map((p) => ({
          pid: Number(p[0]),
          user: p[1],
          cpu: Number(p[2]),
          mem: Number(p[3]),
          rss: Number(p[4]) * 1024,
          age: Number(p[5]),
          name: p[6],
          args: p.slice(7).join(" ") || p[6],
        }));
      error = "";
    } catch (e) {
      error = String(e);
    } finally {
      polling = false;
    }
  }

  poll();
  const timer = setInterval(() => {
    if (active && !paused) poll();
  }, 3000);
  onDestroy(() => clearInterval(timer));

  const shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const list = procs.filter((p) => !q || p.args.toLowerCase().includes(q) || p.user.toLowerCase().includes(q) || String(p.pid) === q);
    const key = sortKey;
    return [...list].sort((a, b) => (key === "pid" ? a.pid - b.pid : key === "age" ? a.age - b.age : b[key] - a[key]));
  });

  /** Try as the login user first; processes of other users need sudo. */
  async function privileged(cmd: string) {
    const first = await host.run(cmd);
    if (first.code === 0) return;
    if (/not permitted|permission denied/i.test(first.out)) {
      await host.ok(cmd, { sudo: true });
      return;
    }
    throw new Error(first.out || "The command failed");
  }

  async function kill(p: Proc, signal: "TERM" | "KILL") {
    const ok = await confirmDialog({
      title: `${signal === "KILL" ? "Force kill" : "End"} ${p.name} (${p.pid})?`,
      message: signal === "KILL"
        ? "The process is stopped immediately, without a chance to save or clean up."
        : "The process is asked to stop (SIGTERM).",
      confirm: signal === "KILL" ? "Force Kill" : "End Process",
      danger: true,
    });
    if (!ok) return;
    try {
      await privileged(`kill -${signal} ${p.pid}`);
      toast(`Sent SIG${signal} to ${p.name} (${p.pid})`, true);
      setTimeout(poll, 600);
    } catch (e) {
      toast(e);
    }
  }

  async function renice(p: Proc) {
    const value = await inputDialog({
      title: `Priority of ${p.name}`,
      message: "Niceness from -20 (highest priority) to 19 (lowest). Raising priority needs root.",
      value: "10",
      confirm: "Set",
      icon: "question",
    });
    const n = Number(value);
    if (value === null || !Number.isInteger(n) || n < -20 || n > 19) return;
    try {
      await privileged(`renice -n ${n} -p ${p.pid}`);
      toast(`Set the niceness of ${p.name} to ${n}`, true);
    } catch (e) {
      toast(e);
    }
  }

  function menu(e: MouseEvent, p: Proc) {
    selected = p.pid;
    showMenu(e, [
      { label: "End Process", icon: "stop", action: () => kill(p, "TERM") },
      { label: "Force Kill", icon: "close", danger: true, action: () => kill(p, "KILL") },
      { label: "Change Priority…", action: () => renice(p) },
      { separator: true },
      { label: "Copy Command Line", icon: "copy", action: () => navigator.clipboard.writeText(p.args) },
      { label: "Copy PID", action: () => navigator.clipboard.writeText(String(p.pid)) },
    ]);
  }

  function age(s: number) {
    if (s < 60) return `${s}s`;
    if (s < 3600) return `${Math.floor(s / 60)}m`;
    if (s < 86400) return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
    return `${Math.floor(s / 86400)}d ${Math.floor((s % 86400) / 3600)}h`;
  }
</script>

<div class="sv-fill">
  <div class="sv-toolbar bar">
    <div class="sv-search"><Icon name="search" size={13} /><input bind:value={query} placeholder="Filter by command, user or PID" spellcheck="false" /></div>
    <span class="count">{shown.length} of {procs.length} processes</span>
    <div class="grow"></div>
    <button class="sv-mini" onclick={() => (paused = !paused)}><Icon name={paused ? "play" : "pause"} size={11} /> {paused ? "Resume" : "Pause"}</button>
    <button class="sv-mini" onclick={poll}><Icon name="refresh" size={12} /> Refresh</button>
  </div>
  {#if error}<p class="sv-note warn">{error}</p>{/if}
  <div class="scroll">
    <table class="sv-table">
      <thead>
        <tr>
          <th class="sortable num" onclick={() => (sortKey = "pid")}>PID</th>
          <th>User</th>
          <th class="sortable num" onclick={() => (sortKey = "cpu")}>CPU %{sortKey === "cpu" ? " ↓" : ""}</th>
          <th class="sortable num" onclick={() => (sortKey = "mem")}>Memory{sortKey === "mem" ? " ↓" : ""}</th>
          <th class="sortable num" onclick={() => (sortKey = "age")}>Running</th>
          <th>Command</th>
          <th></th>
        </tr>
      </thead>
      <tbody>
        {#each shown as p (p.pid)}
          <tr class:selected={selected === p.pid} onclick={() => (selected = p.pid)} oncontextmenu={(e) => menu(e, p)}>
            <td class="num mono">{p.pid}</td>
            <td>{p.user}</td>
            <td class="num" class:hot={p.cpu >= 50}>{p.cpu.toFixed(1)}</td>
            <td class="num">{formatBytes(p.rss)} <span class="dim">{p.mem.toFixed(1)}%</span></td>
            <td class="num">{age(p.age)}</td>
            <td class="cmd mono" title={p.args}>{p.args}</td>
            <td class="act"><button class="sv-mini" title="End process" aria-label="End process" onclick={(e) => { e.stopPropagation(); kill(p, "TERM"); }}><Icon name="close" size={10} /></button></td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
</div>

<style>
  .bar {
    padding: 12px 18px 0;
  }
  .count {
    font-size: 12px;
    color: var(--text-3);
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 12px 12px 18px;
  }
  .cmd {
    max-width: 520px;
    font-size: 11.5px;
  }
  .dim {
    color: var(--text-3);
  }
  .hot {
    color: var(--orange);
    font-weight: 600;
  }
  .act {
    width: 30px;
  }
  .act .sv-mini {
    height: 20px;
    padding: 0 6px;
    opacity: 0;
  }
  tr:hover .act .sv-mini {
    opacity: 1;
  }
  .sv-note {
    margin: 0 18px 10px;
  }
</style>
