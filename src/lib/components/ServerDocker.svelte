<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import { shq, type Host } from "../host";
  import { confirmDialog, openTerminal, profileById, showMenu, toast } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { host, active, profileId }: { host: Host; active: boolean; profileId: string } = $props();

  interface Container { ID: string; Names: string; Image: string; State: string; Status: string; Ports: string; RunningFor: string }
  interface Image { ID: string; Repository: string; Tag: string; Size: string; CreatedSince: string }
  interface Stat { CPUPerc: string; MemUsage: string }

  let phase = $state<"checking" | "ready" | "missing" | "down" | "error">("checking");
  let message = $state("");
  let sudo = $state(false);
  let view = $state<"containers" | "images">("containers");
  let containers = $state<Container[]>([]);
  let images = $state<Image[]>([]);
  let stats = $state<Record<string, Stat>>({});
  let usage = $state("");
  let selected = $state<string | null>(null);
  let busy = $state<string | null>(null);
  let query = $state("");

  const docker = (args: string) => `docker ${args}`;
  const run = (args: string) => host.ok(docker(args), { sudo });

  /** Is Docker here, running, and usable without sudo? */
  async function detect() {
    phase = "checking";
    let r = await host.run("docker info --format '{{.ServerVersion}}' 2>&1");
    if (/command not found|not found/i.test(r.out) && r.code !== 0) {
      phase = "missing";
      return;
    }
    if (/permission denied/i.test(r.out)) {
      r = await host.run("docker info --format '{{.ServerVersion}}' 2>&1", { sudo: true });
      sudo = true;
    }
    if (r.code !== 0) {
      phase = /Cannot connect|Is the docker daemon running/i.test(r.out) ? "down" : "error";
      message = r.out;
      return;
    }
    phase = "ready";
    await refresh();
  }

  const parse = <T,>(out: string): T[] => out.split("\n").filter((l) => l.startsWith("{")).map((l) => JSON.parse(l) as T);

  let refreshing = false;
  async function refresh() {
    if (refreshing) return;
    refreshing = true;
    try {
      containers = parse<Container>(await run("ps -a --no-trunc --format '{{json .}}'"));
      if (view === "images") images = parse<Image>(await run("images --format '{{json .}}'"));
      const running = containers.filter((c) => c.State === "running").length;
      if (running) {
        const s: Record<string, Stat> = {};
        for (const st of parse<Stat & { Name: string }>(await run("stats --no-stream --format '{{json .}}'"))) s[st.Name] = st;
        stats = s;
      }
    } catch (e) {
      toast(e);
    } finally {
      refreshing = false;
    }
  }

  detect().catch((e) => {
    phase = "error";
    message = String(e);
  });
  const timer = setInterval(() => {
    if (active && phase === "ready" && !busy) refresh();
  }, 6000);
  onDestroy(() => {
    clearInterval(timer);
    stopLive();
  });

  const shown = $derived(
    containers.filter((c) => !query.trim() || `${c.Names} ${c.Image}`.toLowerCase().includes(query.trim().toLowerCase())),
  );
  const current = $derived(containers.find((c) => c.Names === selected) ?? null);

  function tone(c: Container) {
    if (c.State === "running") return /unhealthy/.test(c.Status) ? "tone-warn" : "tone-good";
    if (c.State === "restarting" || c.State === "paused") return "tone-warn";
    if (c.State === "exited" && !/Exited \(0\)/.test(c.Status)) return "tone-bad";
    return "tone-off";
  }

  async function act(action: string, c: Container) {
    if (action === "rm") {
      const ok = await confirmDialog({
        title: `Remove ${c.Names}?`,
        message: c.State === "running" ? "It is running and will be stopped first. Its data is lost unless it lives in a volume." : "Its data is lost unless it lives in a volume.",
        confirm: "Remove",
        danger: true,
      });
      if (!ok) return;
    }
    if (action === "stop" && !(await confirmDialog({ title: `Stop ${c.Names}?`, confirm: "Stop", danger: true }))) return;
    busy = action;
    try {
      await run(`${action === "rm" ? "rm -f" : action} ${shq(c.Names)}`);
      toast(`${{ start: "Started", stop: "Stopped", restart: "Restarted", pause: "Paused", unpause: "Resumed", rm: "Removed" }[action] ?? action} ${c.Names}`, true);
      if (action === "rm" && selected === c.Names) selected = null;
    } catch (e) {
      toast(e);
    } finally {
      busy = null;
      refresh();
    }
  }

  function shell(c: Container) {
    const profile = profileById(profileId);
    if (!profile) return;
    const cmd = `${sudo ? "sudo " : ""}docker exec -it ${shq(c.Names)} sh -c 'command -v bash >/dev/null && exec bash || exec sh'`;
    openTerminal(profile, { initial: cmd, title: `${c.Names} (container)` });
  }

  function rowMenu(e: MouseEvent, c: Container) {
    selected = c.Names;
    openLogs();
    const running = c.State === "running";
    showMenu(e, [
      running ? { label: "Stop", icon: "stop", action: () => act("stop", c) } : { label: "Start", icon: "play", action: () => act("start", c) },
      { label: "Restart", icon: "retry", action: () => act("restart", c) },
      c.State === "paused" ? { label: "Resume", action: () => act("unpause", c) } : { label: "Pause", disabled: !running, action: () => act("pause", c) },
      { separator: true },
      { label: "Open Shell", icon: "terminal", disabled: !running, action: () => shell(c) },
      { label: "Inspect", action: () => inspect(c) },
      { separator: true },
      { label: "Remove…", icon: "trash", danger: true, action: () => act("rm", c) },
    ]);
  }

  // ---- logs and inspect ----

  let pane = $state<"logs" | "inspect">("logs");
  let logs = $state<string[]>([]);
  let tail = $state(300);
  let live = $state(false);
  let stopFollow: (() => void) | null = null;
  let logQuery = $state("");
  let onlyMatches = $state(false);
  let wrap = $state(true);
  let logBox = $state<HTMLDivElement>();
  let inspectText = $state("");

  async function openLogs() {
    stopLive();
    pane = "logs";
    const name = selected;
    if (!name) return;
    try {
      const out = await host.run(docker(`logs --tail ${tail} --timestamps ${shq(name)} 2>&1`), { sudo });
      if (selected !== name) return;
      logs = out.out.split("\n").filter(Boolean);
      await tick();
      if (logBox) logBox.scrollTop = logBox.scrollHeight;
    } catch (e) {
      logs = [String(e)];
    }
  }

  async function startLive() {
    const name = selected;
    if (!name || stopFollow) return;
    let partial = "";
    const token = ++liveToken;
    try {
      const stop = await host.stream(docker(`logs -f --tail 0 --timestamps ${shq(name)} 2>&1`), sudo, async (chunk) => {
        if (selected !== name) return;
        const parts = (partial + chunk).split("\n");
        partial = parts.pop() ?? "";
        logs.push(...parts.filter(Boolean));
        if (logs.length > 20000) logs.splice(0, logs.length - 20000);
        await tick();
        if (logBox && logBox.scrollHeight - logBox.scrollTop - logBox.clientHeight < 80) logBox.scrollTop = logBox.scrollHeight;
      });
      if (token !== liveToken || selected !== name) {
        stop();
        return;
      }
      stopFollow = stop;
      live = true;
    } catch (e) {
      toast(e);
    }
  }

  let liveToken = 0;
  function stopLive() {
    liveToken++;
    stopFollow?.();
    stopFollow = null;
    live = false;
  }

  async function inspect(c: Container) {
    selected = c.Names;
    stopLive();
    pane = "inspect";
    inspectText = "Loading…";
    try {
      inspectText = JSON.stringify(JSON.parse(await run(`inspect ${shq(c.Names)}`)), null, 2);
    } catch (e) {
      inspectText = String(e);
    }
  }

  const needle = $derived(logQuery.trim().toLowerCase());
  const visibleLogs = $derived(onlyMatches && needle ? logs.filter((l) => l.toLowerCase().includes(needle)) : logs);
  const hitCount = $derived(needle ? logs.filter((l) => l.toLowerCase().includes(needle)).length : 0);

  function segments(text: string) {
    if (!needle) return [{ text, mark: false }];
    const out: { text: string; mark: boolean }[] = [];
    const lower = text.toLowerCase();
    let at = 0;
    for (let i = lower.indexOf(needle); i !== -1; i = lower.indexOf(needle, i + needle.length)) {
      if (i > at) out.push({ text: text.slice(at, i), mark: false });
      out.push({ text: text.slice(i, i + needle.length), mark: true });
      at = i + needle.length;
    }
    if (at < text.length) out.push({ text: text.slice(at), mark: false });
    return out;
  }

  // ---- images ----

  async function showImages() {
    view = "images";
    try {
      images = parse<Image>(await run("images --format '{{json .}}'"));
      usage = await run("system df");
    } catch (e) {
      toast(e);
    }
  }

  async function removeImage(img: Image) {
    if (!(await confirmDialog({ title: `Remove image ${img.Repository}:${img.Tag}?`, confirm: "Remove", danger: true }))) return;
    try {
      await run(`rmi ${shq(img.ID)}`);
      showImages();
    } catch (e) {
      toast(e);
    }
  }

  async function prune() {
    const ok = await confirmDialog({
      title: "Clean up unused Docker data?",
      message: "Removes stopped containers, unused networks, dangling images and build cache (docker system prune). Volumes are kept.",
      confirm: "Clean Up",
      danger: true,
    });
    if (!ok) return;
    busy = "prune";
    try {
      const out = await run("system prune -f");
      toast(out.split("\n").pop() || "Cleaned up", true);
      showImages();
    } catch (e) {
      toast(e);
    } finally {
      busy = null;
    }
  }
</script>

{#if phase === "checking"}
  <p class="sv-empty">Looking for Docker…</p>
{:else if phase === "missing"}
  <div class="sv-page"><p class="sv-note">Docker isn’t installed on this server.</p></div>
{:else if phase === "down" || phase === "error"}
  <div class="sv-page">
    <p class="sv-note warn">{phase === "down" ? "Docker is installed but its daemon isn’t running." : "Docker couldn’t be reached."}</p>
    <pre class="sv-pre">{message}</pre>
    <button class="btn" onclick={detect}>Try Again</button>
  </div>
{:else}
  <div class="sv-fill">
    <div class="sv-toolbar top">
      <div class="seg">
        <button class:on={view === "containers"} onclick={() => (view = "containers")}>Containers <span>{containers.length}</span></button>
        <button class:on={view === "images"} onclick={showImages}>Images</button>
      </div>
      {#if view === "containers"}
        <div class="sv-search"><Icon name="search" size={13} /><input bind:value={query} placeholder="Filter containers" spellcheck="false" /></div>
      {/if}
      {#if sudo}<span class="sv-pill tone-info" title="Your user isn’t in the docker group, so commands run through sudo">via sudo</span>{/if}
      <div class="grow"></div>
      <button class="sv-mini" disabled={!!busy} onclick={prune}><Icon name="trash" size={12} /> Clean Up…</button>
      <button class="sv-mini" onclick={() => (view === "images" ? showImages() : refresh())}><Icon name="refresh" size={12} /> Refresh</button>
    </div>

    {#if view === "containers"}
      <div class="split">
        <div class="list">
          <table class="sv-table">
            <thead><tr><th>Name</th><th>Image</th><th>Status</th><th class="num">CPU</th><th>Memory</th><th>Ports</th></tr></thead>
            <tbody>
              {#each shown as c (c.ID)}
                <tr class:selected={selected === c.Names} onclick={() => { selected = c.Names; openLogs(); }} oncontextmenu={(e) => rowMenu(e, c)}>
                  <td><span class="sv-pill {tone(c)}">●</span> <b>{c.Names}</b></td>
                  <td class="mono dim" title={c.Image}>{c.Image}</td>
                  <td>{c.Status}</td>
                  <td class="num">{stats[c.Names]?.CPUPerc ?? ""}</td>
                  <td class="dim">{stats[c.Names]?.MemUsage?.split(" / ")[0] ?? ""}</td>
                  <td class="mono dim ports" title={c.Ports}>{c.Ports}</td>
                </tr>
              {:else}
                <tr><td colspan="6" class="sv-empty">No containers.</td></tr>
              {/each}
            </tbody>
          </table>
        </div>

        {#if current}
          <div class="detail">
            <div class="sv-toolbar">
              <b class="title">{current.Names}</b>
              <span class="sv-pill {tone(current)}">{current.State}</span>
              <div class="grow"></div>
              {#if current.State === "running"}
                <button class="sv-mini" disabled={!!busy} onclick={() => act("stop", current!)}><Icon name="stop" size={11} /> Stop</button>
              {:else}
                <button class="sv-mini" disabled={!!busy} onclick={() => act("start", current!)}><Icon name="play" size={10} /> Start</button>
              {/if}
              <button class="sv-mini" disabled={!!busy} onclick={() => act("restart", current!)}><Icon name="retry" size={11} /> Restart</button>
              <button class="sv-mini" disabled={current.State !== "running"} onclick={() => shell(current!)}><Icon name="terminal" size={12} /> Shell</button>
              <button class="sv-mini" class:on={pane === "inspect"} onclick={() => (pane === "inspect" ? openLogs() : inspect(current!))}>{pane === "inspect" ? "Logs" : "Inspect"}</button>
            </div>
            {#if pane === "logs"}
              <div class="sv-toolbar">
                <button class="sv-mini live" class:on={live} onclick={() => (live ? stopLive() : startLive())}><span class="dot"></span>{live ? "Live" : "Go Live"}</button>
                <select class="field small" bind:value={tail} onchange={openLogs} aria-label="Lines">
                  <option value={100}>100 lines</option><option value={300}>300 lines</option><option value={1000}>1,000 lines</option><option value={5000}>5,000 lines</option>
                </select>
                <div class="sv-search"><Icon name="search" size={12} /><input bind:value={logQuery} placeholder="Search logs" spellcheck="false" />{#if needle}<span class="hits">{hitCount}</span>{/if}</div>
                <label class="check"><input type="checkbox" bind:checked={onlyMatches} /> Matches only</label>
                <label class="check"><input type="checkbox" bind:checked={wrap} /> Wrap</label>
              </div>
              <div class="logs mono" class:wrap bind:this={logBox}>
                {#each visibleLogs as line, i (i)}
                  <div class="line" class:err={/\b(error|fatal|panic|exception)\b/i.test(line)}>{#each segments(line) as s}{#if s.mark}<mark>{s.text}</mark>{:else}{s.text}{/if}{/each}</div>
                {:else}
                  <p class="sv-empty">No log lines.</p>
                {/each}
              </div>
            {:else}
              <pre class="sv-pre inspect">{inspectText}</pre>
            {/if}
          </div>
        {/if}
      </div>
    {:else}
      <div class="sv-page images">
        {#if usage}<pre class="sv-pre usage">{usage}</pre>{/if}
        <table class="sv-table">
          <thead><tr><th>Repository</th><th>Tag</th><th>ID</th><th>Size</th><th>Created</th><th></th></tr></thead>
          <tbody>
            {#each images as img (img.ID + img.Tag)}
              <tr>
                <td><b>{img.Repository}</b></td><td>{img.Tag}</td><td class="mono dim">{img.ID.replace("sha256:", "").slice(0, 12)}</td>
                <td>{img.Size}</td><td class="dim">{img.CreatedSince}</td>
                <td><button class="sv-mini danger" onclick={() => removeImage(img)}><Icon name="trash" size={11} /></button></td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </div>
{/if}

<style>
  .top {
    padding: 12px 18px 0;
  }
  .seg {
    display: flex;
    padding: 2px;
    border-radius: 8px;
    background: var(--control);
  }
  .seg button {
    height: 24px;
    padding: 0 10px;
    border-radius: 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-2);
  }
  .seg button.on {
    background: var(--control-active);
    color: var(--text);
  }
  .seg span {
    color: var(--text-3);
  }
  .split {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: 0 18px 12px;
    gap: 10px;
  }
  .list {
    flex: 1 1 40%;
    min-height: 120px;
    overflow: auto;
    border-radius: 10px;
    box-shadow: inset 0 0 0 0.5px var(--separator);
  }
  .detail {
    flex: 1 1 60%;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .detail .sv-toolbar {
    margin-bottom: 8px;
  }
  .title {
    font-size: 14px;
  }
  .dim {
    color: var(--text-2);
  }
  .ports {
    max-width: 220px;
  }
  .field.small {
    height: 24px;
    width: auto;
    font-size: 12px;
    padding: 0 6px;
  }
  .hits {
    font-size: 11px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--text-2);
  }
  .check input {
    accent-color: var(--accent);
    margin: 0;
  }
  .live .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-3);
  }
  .live.on {
    color: var(--red);
  }
  .live.on .dot {
    background: var(--red);
    animation: pulse 1.2s ease-in-out infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.3;
    }
  }
  .logs {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 8px 0;
    border-radius: 10px;
    background: var(--surface-chrome);
    font-size: 12px;
    line-height: 1.5;
    user-select: text;
  }
  .line {
    padding: 0 12px;
    white-space: pre;
  }
  .logs.wrap .line {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .line.err {
    color: #ff7b72;
  }
  mark {
    background: #ffd426;
    color: #000;
    border-radius: 2px;
  }
  .inspect {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .images .usage {
    margin-bottom: 12px;
    white-space: pre;
  }
</style>
