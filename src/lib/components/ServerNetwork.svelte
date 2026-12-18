<script lang="ts">
  import { shq, type Host } from "../host";
  import { confirmDialog, toast } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { host, sshPort: profilePort }: { host: Host; sshPort: number } = $props();

  // The port sshd really listens on, which differs from the profile's when the
  // server sits behind NAT or a port forward. $SSH_CONNECTION ends with it.
  // svelte-ignore state_referenced_locally
  let sshPort = $state(profilePort);
  // svelte-ignore state_referenced_locally
  host.run("echo $SSH_CONNECTION").then((r) => {
    const port = Number(r.out.trim().split(/\s+/)[3]);
    if (port > 0) sshPort = port;
  }).catch(() => {});

  interface Port { proto: string; address: string; port: string; process: string }

  let ports = $state<Port[]>([]);
  let portsNote = $state("");
  let fw = $state<{ installed: boolean; active: boolean; rules: { n: number; text: string }[]; raw: string } | null>(null);
  let busy = $state(false);

  // New rule form
  let action = $state("allow");
  let rulePort = $state("");
  let proto = $state("tcp");
  let from = $state("");

  async function loadPorts() {
    // Process names need root; fall back to the list without them.
    let r = await host.run("ss -tulpnH 2>/dev/null", { sudo: true }).catch(() => null);
    if (!r || r.code !== 0) {
      r = await host.run("ss -tulnH 2>/dev/null || netstat -tuln 2>/dev/null");
      portsNote = "Process names need sudo, which wasn’t available.";
    } else {
      portsNote = "";
    }
    ports = r.out
      .split("\n")
      .map((l) => l.trim().split(/\s+/))
      .filter((c) => c.length >= 5 && /^(tcp|udp)/.test(c[0]))
      .map((c) => {
        const local = c[4];
        const cut = local.lastIndexOf(":");
        const proc = (c.slice(6).join(" ").match(/\("([^"]+)",pid=(\d+)/) ?? []).slice(1);
        return {
          proto: c[0],
          address: local.slice(0, cut).replace(/^\[|\]$/g, "") || "*",
          port: local.slice(cut + 1),
          process: proc.length ? `${proc[0]} (${proc[1]})` : "",
        };
      })
      .sort((a, b) => Number(a.port) - Number(b.port) || a.proto.localeCompare(b.proto));
  }

  async function loadFirewall() {
    const r = await host.run("command -v ufw >/dev/null 2>&1 || exit 127; ufw status numbered 2>&1", { sudo: true }).catch((e) => ({ code: 1, out: String(e) }));
    if (r.code === 127) {
      fw = { installed: false, active: false, rules: [], raw: "" };
      return;
    }
    const rules = r.out
      .split("\n")
      .map((l) => l.match(/^\[\s*(\d+)\]\s+(.*)$/))
      .filter((m): m is RegExpMatchArray => !!m)
      .map((m) => ({ n: Number(m[1]), text: m[2].trim().replace(/\s{2,}/g, "  ·  ") }));
    fw = { installed: true, active: /Status: active/.test(r.out), rules, raw: r.out };
  }

  async function refresh() {
    busy = true;
    try {
      await Promise.all([loadPorts(), loadFirewall()]);
    } catch (e) {
      toast(e);
    } finally {
      busy = false;
    }
  }
  refresh();

  async function ufw(args: string, done: string) {
    busy = true;
    try {
      await host.ok(`ufw ${args} 2>&1`, { sudo: true });
      toast(done, true);
      await loadFirewall();
    } catch (e) {
      toast(e);
    } finally {
      busy = false;
    }
  }

  async function toggle() {
    if (!fw) return;
    if (fw.active) {
      if (await confirmDialog({ title: "Turn the firewall off?", message: "All ports become reachable as far as ufw is concerned.", confirm: "Turn Off", danger: true }))
        ufw("disable", "Firewall turned off");
      return;
    }
    // Never lock ourselves out: make sure SSH is allowed before enabling.
    const sshAllowed = fw.rules.some((r) => new RegExp(`^(${sshPort}|OpenSSH|22)(/tcp)?\\b`).test(r.text) && /ALLOW/.test(r.text));
    const ok = await confirmDialog({
      title: "Turn the firewall on?",
      message: sshAllowed
        ? "Incoming connections not allowed by a rule will be blocked."
        : `SSH (port ${sshPort}) isn’t allowed yet; it will be allowed first so this connection keeps working. Other incoming connections not allowed by a rule will be blocked.`,
      confirm: "Turn On",
    });
    if (!ok) return;
    if (!sshAllowed) await host.ok(`ufw allow ${sshPort}/tcp 2>&1`, { sudo: true }).catch(toast);
    ufw("--force enable", "Firewall turned on");
  }

  async function addRule() {
    const port = rulePort.trim();
    if (!/^\d{1,5}(:\d{1,5})?$/.test(port)) {
      toast("Enter a port like 8080 or a range like 6000:6100.");
      return;
    }
    if (from.trim() && !/^[0-9a-fA-F:.\/]+$/.test(from.trim())) {
      toast("“From” must be an IP address or network, e.g. 10.0.0.0/8.");
      return;
    }
    const target = proto === "any" ? port : `${port}/${proto}`;
    const args = from.trim()
      ? `${action} from ${shq(from.trim())} to any port ${port}${proto === "any" ? "" : ` proto ${proto}`}`
      : `${action} ${shq(target)}`;
    await ufw(args, `Added: ${action} ${target}${from ? ` from ${from}` : ""}`);
    rulePort = "";
    from = "";
  }

  async function removeRule(rule: { n: number; text: string }) {
    if (new RegExp(`^(${sshPort}|OpenSSH|22)\\b`).test(rule.text) && fw?.active) {
      if (!(await confirmDialog({ title: "Remove the SSH rule?", message: "With the firewall on, this can cut off SSH access to the server — including this connection.", confirm: "Remove Anyway", danger: true }))) return;
    } else if (!(await confirmDialog({ title: `Remove rule ${rule.n}?`, message: rule.text, confirm: "Remove", danger: true }))) return;
    ufw(`--force delete ${rule.n}`, `Removed rule ${rule.n}`);
  }
</script>

<div class="sv-page">
  <div class="sv-toolbar">
    <h3 class="h">Listening ports</h3>
    <div class="grow"></div>
    <button class="sv-mini" disabled={busy} onclick={refresh}><Icon name="refresh" size={12} /> Refresh</button>
  </div>
  {#if portsNote}<p class="sv-note">{portsNote}</p>{/if}
  <div class="sv-card tight">
    <table class="sv-table">
      <thead><tr><th>Protocol</th><th>Address</th><th class="num">Port</th><th>Process</th></tr></thead>
      <tbody>
        {#each ports as p}
          <tr><td>{p.proto}</td><td class="mono">{p.address}</td><td class="num mono"><b>{p.port}</b></td><td>{p.process}</td></tr>
        {:else}
          <tr><td colspan="4" class="sv-empty">{busy ? "Loading…" : "Nothing is listening."}</td></tr>
        {/each}
      </tbody>
    </table>
  </div>

  <div class="sv-toolbar fwbar">
    <h3 class="h">Firewall (ufw)</h3>
    {#if fw?.installed}
      <span class="sv-pill {fw.active ? 'tone-good' : 'tone-off'}">{fw.active ? "on" : "off"}</span>
      <div class="grow"></div>
      <button class="sv-mini" disabled={busy} onclick={toggle}>{fw.active ? "Turn Off…" : "Turn On…"}</button>
    {/if}
  </div>
  {#if fw && !fw.installed}
    <p class="sv-note">ufw isn’t installed on this server.</p>
  {:else if fw}
    <div class="sv-card tight">
      {#each fw.rules as r (r.n)}
        <div class="rule">
          <span class="n mono">{r.n}</span>
          <span class="text mono">{r.text}</span>
          <button class="sv-mini danger" disabled={busy} onclick={() => removeRule(r)} aria-label="Remove rule {r.n}"><Icon name="trash" size={11} /></button>
        </div>
      {:else}
        <p class="sv-empty small">No rules{fw.active ? "" : " (the firewall is off)"}.</p>
      {/each}
    </div>
    <div class="add">
      <select class="field" bind:value={action} aria-label="Action">
        <option value="allow">Allow</option><option value="deny">Deny</option><option value="limit">Limit</option>
      </select>
      <input class="field mono" bind:value={rulePort} placeholder="Port, e.g. 443" aria-label="Port" />
      <select class="field" bind:value={proto} aria-label="Protocol">
        <option value="tcp">TCP</option><option value="udp">UDP</option><option value="any">Any</option>
      </select>
      <input class="field mono" bind:value={from} placeholder="From (optional), e.g. 10.0.0.0/8" aria-label="From" />
      <button class="btn primary" disabled={busy || !rulePort.trim()} onclick={addRule}>Add Rule</button>
    </div>
  {:else}
    <p class="sv-empty">Loading…</p>
  {/if}
</div>

<style>
  .h {
    margin: 0;
    font-size: 13px;
  }
  .tight {
    padding: 4px;
  }
  .fwbar {
    margin-top: 18px;
  }
  .rule {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 5px 8px;
    border-radius: 6px;
  }
  .rule:hover {
    background: var(--control);
  }
  .n {
    width: 26px;
    color: var(--text-3);
    font-size: 11px;
  }
  .text {
    flex: 1;
    font-size: 12px;
    user-select: text;
  }
  .small {
    margin: 16px 0;
  }
  .add {
    display: grid;
    grid-template-columns: 90px 140px 80px 1fr auto;
    gap: 8px;
    margin-top: 10px;
  }
  select.field option {
    background: var(--bg-elevated);
  }
</style>
