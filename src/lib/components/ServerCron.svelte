<script lang="ts">
  import type { Host } from "../host";
  import { toast } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { host, login }: { host: Host; login: string } = $props();

  let who = $state<"me" | "root">("me");
  let text = $state("");
  let saved = $state("");
  let loading = $state(false);
  let saving = $state(false);
  let error = $state("");

  let ticket = 0;
  let loadFailed = $state(false);

  async function load() {
    const mine = ++ticket;
    const target = who;
    // Never show (and so never save) one user's crontab as another's.
    text = saved = "";
    loading = true;
    loadFailed = false;
    error = "";
    try {
      const r = await host.run("crontab -l 2>&1", { sudo: target === "root" });
      if (mine !== ticket) return;
      if (r.code === 0 || /no crontab/i.test(r.out)) {
        // "no crontab for x" just means it's empty.
        text = saved = r.code === 0 ? r.out + (r.out ? "\n" : "") : "";
      } else {
        error = r.out;
        loadFailed = true;
      }
    } catch (e) {
      if (mine !== ticket) return;
      error = String(e);
      loadFailed = true;
    } finally {
      if (mine === ticket) loading = false;
    }
  }
  load();

  async function save() {
    saving = true;
    try {
      const body = text.endsWith("\n") || !text ? text : text + "\n";
      await host.ok("crontab - 2>&1", { sudo: who === "root", input: body });
      saved = text = body;
      toast(`Saved the crontab of ${who === "root" ? "root" : login}`, true);
    } catch (e) {
      toast(e);
    } finally {
      saving = false;
    }
  }

  const NAMES: Record<string, string> = {
    "@reboot": "at every boot",
    "@hourly": "every hour",
    "@daily": "every day at midnight",
    "@midnight": "every day at midnight",
    "@weekly": "every Sunday at midnight",
    "@monthly": "on the 1st of every month",
    "@yearly": "every 1 January",
    "@annually": "every 1 January",
  };
  const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

  /** A plain-language reading of common schedules; others are shown as written. */
  function describe(fields: string[]): string {
    if (fields.length === 1) return NAMES[fields[0]] ?? fields[0];
    const [min, hour, dom, mon, dow] = fields;
    const pad = (n: string) => n.padStart(2, "0");
    const everyN = (f: string) => f.match(/^\*\/(\d+)$/)?.[1];
    const isNum = (f: string) => /^\d+$/.test(f);
    if (min === "*" && hour === "*" && dom === "*" && mon === "*" && dow === "*") return "every minute";
    if (everyN(min) && hour === "*" && dom === "*" && mon === "*" && dow === "*") return `every ${everyN(min)} minutes`;
    if (isNum(min) && everyN(hour) && dom === "*" && mon === "*" && dow === "*") return `every ${everyN(hour)} hours at :${pad(min)}`;
    if (isNum(min) && hour === "*" && dom === "*" && mon === "*" && dow === "*") return `every hour at :${pad(min)}`;
    if (isNum(min) && isNum(hour)) {
      const time = `${pad(hour)}:${pad(min)}`;
      if (dom === "*" && mon === "*" && dow === "*") return `every day at ${time}`;
      if (dom === "*" && mon === "*" && isNum(dow)) return `every ${DAYS[Number(dow)]} at ${time}`;
      if (dom === "*" && mon === "*" && dow === "1-5") return `weekdays at ${time}`;
      if (isNum(dom) && mon === "*" && dow === "*") return `day ${dom} of every month at ${time}`;
    }
    return fields.join(" ");
  }

  const jobs = $derived(
    text
      .split("\n")
      .map((l) => l.trim())
      .filter((l) => l && !l.startsWith("#") && !/^[A-Za-z_][A-Za-z0-9_]*=/.test(l))
      .map((l) => {
        const parts = l.split(/\s+/);
        const n = parts[0].startsWith("@") ? 1 : 5;
        return { when: describe(parts.slice(0, n)), command: parts.slice(n).join(" ") };
      }),
  );

  function addExample() {
    text = (text && !text.endsWith("\n") ? text + "\n" : text) + "# every day at 02:30\n30 2 * * * /path/to/script.sh >> /var/log/myjob.log 2>&1\n";
  }
</script>

<div class="sv-fill page">
  <div class="sv-toolbar">
    <div class="seg">
      <button class:on={who === "me"} onclick={() => { who = "me"; load(); }}>{login || "Your user"}</button>
      <button class:on={who === "root"} onclick={() => { who = "root"; load(); }}>root</button>
    </div>
    <span class="hint">minute · hour · day of month · month · day of week · command</span>
    <div class="grow"></div>
    <button class="sv-mini" onclick={addExample}><Icon name="plus" size={11} /> Example</button>
    <button class="sv-mini" disabled={text === saved} onclick={() => (text = saved)}>Revert</button>
    <button class="btn primary" disabled={saving || loading || loadFailed || text === saved} onclick={save}>{saving ? "Saving…" : "Save"}</button>
  </div>
  {#if error}<p class="sv-note warn">{error}</p>{/if}
  <div class="cols">
    <textarea class="mono" bind:value={text} spellcheck="false" wrap="off" placeholder={loading ? "Loading…" : "No jobs yet."} aria-label="crontab"></textarea>
    <div class="sv-card jobs">
      <h3>Schedule</h3>
      {#each jobs as j}
        <div class="job"><span class="when">{j.when}</span><span class="cmd mono" title={j.command}>{j.command}</span></div>
      {:else}
        <p class="empty">No scheduled jobs.</p>
      {/each}
    </div>
  </div>
</div>

<style>
  .page {
    padding: 12px 18px 16px;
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
  .hint {
    font-size: 11px;
    color: var(--text-3);
  }
  .cols {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(220px, 2fr);
    gap: 12px;
  }
  textarea {
    min-height: 0;
    padding: 10px 12px;
    border: 0;
    border-radius: 10px;
    resize: none;
    background: var(--surface-chrome);
    color: var(--text);
    font-size: 12.5px;
    line-height: 1.6;
    user-select: text;
  }
  textarea:focus {
    outline: none;
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 50%, transparent);
  }
  .jobs {
    overflow: auto;
  }
  .job {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 0;
    box-shadow: inset 0 -0.5px 0 var(--separator);
  }
  .when {
    font-weight: 550;
  }
  .cmd {
    font-size: 11.5px;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty {
    color: var(--text-3);
    font-size: 12px;
  }
</style>
