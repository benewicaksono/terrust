<script lang="ts">
  import { onDestroy } from "svelte";
  import { formatBytes } from "../api";
  import type { Host } from "../host";
  import Sparkline from "./Sparkline.svelte";

  let { host, active }: { host: Host; active: boolean } = $props();

  // One round trip gathers everything; sections are separated by "@@".
  const PROBE = [
    "cat /proc/loadavg",
    "head -1 /proc/stat",
    "grep -E '^(MemTotal|MemAvailable|SwapTotal|SwapFree):' /proc/meminfo",
    "df -P -B1 -x tmpfs -x devtmpfs -x overlay -x squashfs -x efivarfs 2>/dev/null | tail -n +2",
    "tail -n +3 /proc/net/dev",
    "cat /proc/uptime",
    "nproc",
    "nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu --format=csv,noheader,nounits 2>/dev/null || true",
    // Jetson boards expose GPU load (per mille) here instead.
    "cat /sys/devices/gpu.0/load 2>/dev/null || cat /sys/devices/platform/gpu.0/load 2>/dev/null || cat /sys/devices/platform/17000000.gpu/load 2>/dev/null || true",
    "for z in /sys/class/thermal/thermal_zone*; do [ -r \"$z/temp\" ] && echo \"$(cat $z/type 2>/dev/null) $(cat $z/temp)\"; done 2>/dev/null; true",
    "hostname; . /etc/os-release 2>/dev/null; echo \"${PRETTY_NAME:-$(uname -s)}\"; uname -r; uname -m",
  ].join("; echo @@; ");

  interface Disk { mount: string; size: number; used: number }
  interface Gpu { name: string; util: number; memUsed: number; memTotal: number; temp: number | null }

  let info = $state({ hostname: "", os: "", kernel: "", arch: "", cores: 0, uptime: 0 });
  let load = $state([0, 0, 0]);
  let cpu = $state(0);
  let mem = $state({ total: 0, used: 0, swapTotal: 0, swapUsed: 0 });
  let disks = $state<Disk[]>([]);
  let gpus = $state<Gpu[]>([]);
  let temps = $state<{ name: string; c: number }[]>([]);
  let net = $state({ rx: 0, tx: 0 });
  let history = $state({ cpu: [] as number[], mem: [] as number[], gpu: [] as number[], rx: [] as number[], tx: [] as number[] });
  let error = $state("");
  let loaded = $state(false);

  let prevCpu: { idle: number; total: number } | null = null;
  let prevNet: { rx: number; tx: number; at: number } | null = null;
  const KEEP = 60;
  const push = (list: number[], v: number) => {
    list.push(v);
    if (list.length > KEEP) list.shift();
  };

  let polling = false;
  async function poll() {
    // One at a time: an overlapping, out-of-order reply would skew the CPU figure.
    if (polling) return;
    polling = true;
    try {
      const out = await host.ok(PROBE);
      const parts = out.split("@@").map((p) => p.trim());
      const [loadavg, stat, meminfo, df, netdev, uptime, nproc, nvidia, jetson, thermal, sys] = parts;

      load = loadavg.split(/\s+/).slice(0, 3).map(Number);

      const nums = stat.split(/\s+/).slice(1).map(Number);
      const idle = (nums[3] ?? 0) + (nums[4] ?? 0);
      const total = nums.reduce((a, b) => a + b, 0);
      if (prevCpu && total > prevCpu.total) cpu = Math.round((1 - (idle - prevCpu.idle) / (total - prevCpu.total)) * 100);
      prevCpu = { idle, total };

      const m: Record<string, number> = {};
      for (const line of meminfo.split("\n")) {
        const [k, v] = line.split(":");
        m[k] = parseInt(v) * 1024;
      }
      mem = {
        total: m.MemTotal || 0,
        used: (m.MemTotal || 0) - (m.MemAvailable || 0),
        swapTotal: m.SwapTotal || 0,
        swapUsed: (m.SwapTotal || 0) - (m.SwapFree || 0),
      };

      disks = df
        .split("\n")
        .map((l) => l.trim().split(/\s+/))
        .filter((c) => c.length >= 6 && !c[5].startsWith("/boot/efi") && !c[5].startsWith("/snap"))
        .map((c) => ({ mount: c.slice(5).join(" "), size: Number(c[1]), used: Number(c[2]) }));

      let rx = 0;
      let tx = 0;
      for (const line of netdev.split("\n")) {
        const [name, rest] = line.split(":");
        if (!rest || name.trim() === "lo") continue;
        const f = rest.trim().split(/\s+/).map(Number);
        rx += f[0];
        tx += f[8];
      }
      const at = Date.now();
      if (prevNet && at > prevNet.at) {
        const secs = (at - prevNet.at) / 1000;
        net = { rx: Math.max(0, (rx - prevNet.rx) / secs), tx: Math.max(0, (tx - prevNet.tx) / secs) };
      }
      prevNet = { rx, tx, at };

      gpus = nvidia
        ? nvidia.split("\n").filter(Boolean).map((l) => {
            const [name, util, used, totalMem, temp] = l.split(",").map((x) => x.trim());
            return { name, util: Number(util), memUsed: Number(used) * 1048576, memTotal: Number(totalMem) * 1048576, temp: Number(temp) };
          })
        : jetson
          ? [{ name: "Jetson GPU", util: Math.round(Number(jetson) / 10), memUsed: 0, memTotal: 0, temp: null }]
          : [];

      temps = thermal
        .split("\n")
        .map((l) => l.trim().split(/\s+/))
        .filter((p) => p.length >= 2 && Number(p[p.length - 1]) > 0)
        .map((p) => ({ name: p.slice(0, -1).join(" "), c: Math.round(Number(p[p.length - 1]) / 1000) }))
        .filter((t) => t.c > 0 && t.c < 150);

      const s = sys.split("\n");
      info = { hostname: s[0] ?? "", os: s[1] ?? "", kernel: s[2] ?? "", arch: s[3] ?? "", cores: Number(nproc) || 0, uptime: Number(uptime.split(/\s+/)[0]) || 0 };

      push(history.cpu, cpu);
      push(history.mem, mem.total ? (mem.used / mem.total) * 100 : 0);
      push(history.gpu, gpus[0]?.util ?? 0);
      push(history.rx, net.rx);
      push(history.tx, net.tx);
      error = "";
      loaded = true;
    } catch (e) {
      error = String(e).replace(/^Error:\s*/, "");
    } finally {
      polling = false;
    }
  }

  let timer: ReturnType<typeof setInterval>;
  poll();
  timer = setInterval(() => {
    if (active) poll();
  }, 2000);
  onDestroy(() => clearInterval(timer));

  const pct = (used: number, total: number) => (total ? Math.round((used / total) * 100) : 0);
  const barClass = (p: number) => (p >= 90 ? "full" : p >= 75 ? "hot" : "");
  function uptimeText(s: number) {
    const d = Math.floor(s / 86400);
    const h = Math.floor((s % 86400) / 3600);
    const m = Math.floor((s % 3600) / 60);
    return d ? `${d} d ${h} h` : h ? `${h} h ${m} min` : `${m} min`;
  }
  const rate = (b: number) => `${formatBytes(Math.round(b))}/s`;
</script>

<div class="sv-page">
  {#if error && !loaded}
    <p class="sv-note warn">{error}</p>
  {:else if !loaded}
    <p class="sv-empty">Reading the server’s vitals…</p>
  {:else}
    <header class="head">
      <div>
        <h2>{info.hostname}</h2>
        <p>{info.os} · {info.kernel} · {info.arch} · {info.cores} cores · up {uptimeText(info.uptime)}</p>
      </div>
      {#if error}<span class="sv-pill tone-warn" title={error}>Update failed</span>{/if}
    </header>

    <div class="grid">
      <div class="sv-card metric">
        <h3>CPU</h3>
        <div class="big">{cpu}<small>%</small></div>
        <Sparkline values={history.cpu} />
        <p class="sub">Load {load.map((l) => l.toFixed(2)).join(" · ")}</p>
      </div>
      <div class="sv-card metric">
        <h3>Memory</h3>
        <div class="big">{pct(mem.used, mem.total)}<small>%</small></div>
        <Sparkline values={history.mem} color="#bf5af2" />
        <p class="sub">{formatBytes(mem.used)} of {formatBytes(mem.total)}{mem.swapTotal ? ` · swap ${formatBytes(mem.swapUsed)}` : ""}</p>
      </div>
      {#each gpus as gpu, i}
        <div class="sv-card metric">
          <h3>GPU{gpus.length > 1 ? ` ${i}` : ""} <span class="dim">{gpu.name}</span></h3>
          <div class="big">{gpu.util}<small>%</small></div>
          {#if i === 0}<Sparkline values={history.gpu} color="#32d74b" />{/if}
          <p class="sub">{gpu.memTotal ? `${formatBytes(gpu.memUsed)} of ${formatBytes(gpu.memTotal)}` : "Shared memory"}{gpu.temp != null ? ` · ${gpu.temp} °C` : ""}</p>
        </div>
      {/each}
      <div class="sv-card metric">
        <h3>Network</h3>
        <div class="big small">↓ {rate(net.rx)}</div>
        <Sparkline values={history.rx} max={1} color="#64d2ff" height={22} />
        <div class="big small">↑ {rate(net.tx)}</div>
        <Sparkline values={history.tx} max={1} color="#ff9f0a" height={22} />
      </div>
    </div>

    <div class="row">
      <div class="sv-card disks">
        <h3>Disks</h3>
        {#each disks as d (d.mount)}
          {@const p = pct(d.used, d.size)}
          <div class="disk">
            <span class="mount mono" title={d.mount}>{d.mount}</span>
            <div class="sv-bar {barClass(p)}"><div style:width="{p}%"></div></div>
            <span class="usage">{p}% · {formatBytes(d.used)} of {formatBytes(d.size)}</span>
          </div>
        {:else}
          <p class="dim">No disks reported.</p>
        {/each}
      </div>
      {#if temps.length}
        <div class="sv-card temps">
          <h3>Temperatures</h3>
          <div class="chips">
            {#each temps as t}
              <span class="sv-pill {t.c >= 85 ? 'tone-bad' : t.c >= 70 ? 'tone-warn' : 'tone-off'}">{t.name} {t.c} °C</span>
            {/each}
          </div>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    margin-bottom: 14px;
  }
  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 650;
  }
  .head p {
    margin: 3px 0 0;
    color: var(--text-2);
    font-size: 12px;
    user-select: text;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
    gap: 12px;
    margin-bottom: 12px;
  }
  .big {
    font-size: 28px;
    font-weight: 650;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
    margin-bottom: 6px;
  }
  .big small {
    font-size: 15px;
    color: var(--text-2);
    margin-left: 2px;
  }
  .big.small {
    font-size: 15px;
    margin: 4px 0 2px;
  }
  .sub,
  .dim {
    margin: 6px 0 0;
    font-size: 11.5px;
    color: var(--text-2);
    font-weight: 400;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
    gap: 12px;
  }
  .row:has(.disks:only-child) {
    grid-template-columns: 1fr;
  }
  .disk {
    display: grid;
    grid-template-columns: minmax(80px, 160px) 1fr auto;
    align-items: center;
    gap: 10px;
    padding: 5px 0;
  }
  .mount {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
  }
  .usage {
    font-size: 11.5px;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
