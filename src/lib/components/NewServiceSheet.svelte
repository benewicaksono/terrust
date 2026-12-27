<script lang="ts">
  import Sheet from "./Sheet.svelte";

  let {
    username,
    create,
    onclose,
  }: {
    username: string;
    /** Write the unit; resolves to whether it worked. */
    create: (name: string, text: string, enable: boolean, start: boolean) => Promise<boolean>;
    onclose: () => void;
  } = $props();

  let sheet = $state<Sheet>();
  let name = $state("");
  let enable = $state(true);
  let start = $state(true);
  let busy = $state(false);

  // The unit file is the only copy of the settings: the fields on the left
  // read their line from it and rewrite just that line.
  // svelte-ignore state_referenced_locally
  let text = $state(`[Unit]
Description=My service
After=network.target

[Service]
Type=simple
User=${username}
WorkingDirectory=/opt/myapp
ExecStart=/usr/bin/env python3 /opt/myapp/main.py
Restart=on-failure
RestartSec=3

[Install]
WantedBy=multi-user.target
`);

  /** The lines of a section, as [first line after its heading, line after its last]. */
  function section(lines: string[], heading: string): [number, number] | null {
    const at = lines.findIndex((l) => l.trim() === `[${heading}]`);
    if (at < 0) return null;
    const next = lines.findIndex((l, i) => i > at && /^\s*\[.+\]\s*$/.test(l));
    return [at + 1, next < 0 ? lines.length : next];
  }

  function find(lines: string[], heading: string, key: string): number {
    const range = section(lines, heading);
    return range ? lines.findIndex((l, i) => i >= range[0] && i < range[1] && l.startsWith(`${key}=`)) : -1;
  }

  function get(heading: string, key: string): string {
    const lines = text.split("\n");
    const at = find(lines, heading, key);
    return at < 0 ? "" : lines[at].slice(key.length + 1);
  }

  function set(heading: string, key: string, value: string) {
    const lines = text.split("\n");
    const at = find(lines, heading, key);
    if (at >= 0) {
      if (value) lines[at] = `${key}=${value}`;
      else lines.splice(at, 1);
    } else if (value) {
      const range = section(lines, heading);
      if (!range) lines.push(`[${heading}]`, `${key}=${value}`, "");
      else {
        // After the section's last setting, before the blank line that ends it.
        let end = range[1];
        while (end > range[0] && !lines[end - 1].trim()) end--;
        lines.splice(end, 0, `${key}=${value}`);
      }
    }
    text = lines.join("\n");
  }

  const base = $derived(name.trim().replace(/\.service$/, ""));
  const valid = $derived(/^[A-Za-z0-9@._:-]+$/.test(base) && !!get("Service", "ExecStart").trim());
  const restart = $derived(get("Service", "Restart") || "no");

  const fields = [
    { id: "desc", label: "Description", section: "Unit", key: "Description", placeholder: "What it does", mono: false },
    { id: "exec", label: "Command", section: "Service", key: "ExecStart", placeholder: "/usr/bin/myapp --port 8080", mono: true },
    { id: "dir", label: "Working folder", section: "Service", key: "WorkingDirectory", placeholder: "Optional", mono: true },
    { id: "user", label: "Run as user", section: "Service", key: "User", placeholder: "root", mono: true },
  ];

  async function submit() {
    if (!valid || busy) return;
    busy = true;
    const done = await create(`${base}.service`, text.endsWith("\n") ? text : text + "\n", enable, start);
    busy = false;
    if (done) sheet?.close();
  }
</script>

<Sheet bind:this={sheet} title="New Service" width={960} height={620} {onclose}>
  <div class="layout">
    <form class="fields" onsubmit={(e) => { e.preventDefault(); submit(); }}>
      <label for="svc-name">Name</label>
      <div class="field name">
        <!-- svelte-ignore a11y_autofocus -->
        <input id="svc-name" class="mono" bind:value={name} placeholder="myapp" autofocus spellcheck="false" autocomplete="off" />
        <span class="mono">.service</span>
      </div>
      {#each fields as f (f.id)}
        <label for="svc-{f.id}">{f.label}</label>
        <input id="svc-{f.id}" class="field" class:mono={f.mono} value={get(f.section, f.key)} placeholder={f.placeholder}
          oninput={(e) => set(f.section, f.key, e.currentTarget.value)} spellcheck="false" autocomplete="off" />
      {/each}
      <label for="svc-restart">If it stops</label>
      <select id="svc-restart" class="field" value={restart} onchange={(e) => set("Service", "Restart", e.currentTarget.value)}>
        <option value="on-failure">Restart after a failure</option>
        <option value="always">Always restart</option>
        <option value="no">Leave it stopped</option>
        {#if !["on-failure", "always", "no"].includes(restart)}<option value={restart}>{restart}</option>{/if}
      </select>
      <div class="checks">
        <label><input type="checkbox" bind:checked={enable} /> Start at boot</label>
        <label><input type="checkbox" bind:checked={start} /> Start now</label>
      </div>
      <button type="submit" hidden aria-hidden="true" tabindex="-1">Create</button>
    </form>

    <div class="file">
      <label for="svc-text">Unit file</label>
      <textarea id="svc-text" class="mono" bind:value={text} spellcheck="false" wrap="off"></textarea>
    </div>
  </div>
  {#snippet footer()}
    <p class="path">Saved as <code>/etc/systemd/system/{base || "name"}.service</code>. Needs root or sudo.</p>
    <button class="btn" onclick={() => sheet?.close()}>Cancel</button>
    <button class="btn primary" disabled={!valid || busy} onclick={submit}>{busy ? "Creating…" : "Create"}</button>
  {/snippet}
</Sheet>

<style>
  .layout {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(240px, 320px) minmax(0, 1fr);
    gap: 22px;
  }
  .fields {
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow-y: auto;
    /* Keep focus rings from being cut off by the scroll area. */
    margin: -4px;
    padding: 4px;
  }
  .fields > label,
  .file > label {
    margin: 0 0 5px;
    font-size: 12px;
    color: var(--text-2);
  }
  .fields > .field {
    flex: none;
    margin-bottom: 14px;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .name:focus-within {
    box-shadow: inset 0 0 0 0.5px var(--accent), 0 0 0 3px color-mix(in srgb, var(--accent) 38%, transparent);
  }
  .name input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    padding: 0;
    background: none;
    user-select: text;
  }
  .name input::placeholder {
    color: var(--text-3);
  }
  .name span {
    color: var(--text-3);
    font-size: 12px;
  }
  select.field option {
    background: var(--bg-elevated);
  }
  .checks {
    display: flex;
    flex-direction: column;
    gap: 9px;
    margin-top: 4px;
  }
  .checks label {
    display: flex;
    align-items: center;
    gap: 7px;
  }
  .checks input {
    margin: 0;
    accent-color: var(--accent);
  }
  .file {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  textarea {
    flex: 1;
    min-height: 0;
    padding: 12px 14px;
    border: 0;
    border-radius: 10px;
    resize: none;
    background: var(--bg-window);
    box-shadow: inset 0 0 0 0.5px var(--border);
    color: var(--text);
    font-size: 12.5px;
    line-height: 1.6;
    white-space: pre;
    user-select: text;
    tab-size: 4;
  }
  textarea:focus {
    outline: none;
    box-shadow: inset 0 0 0 0.5px var(--accent), 0 0 0 3px color-mix(in srgb, var(--accent) 38%, transparent);
  }
  .path {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 12px;
    color: var(--text-3);
    overflow-wrap: anywhere;
  }
  code {
    font-family: var(--font-mono);
    font-size: 11.5px;
    color: var(--text-2);
  }
</style>
