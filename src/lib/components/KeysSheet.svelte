<script lang="ts">
  import { onMount } from "svelte";
  import { api, type KeyInfo, type Profile } from "../api";
  import { Host } from "../host";
  import { profileLabel, toast, ui } from "../state.svelte";
  import Icon from "./Icon.svelte";
  import Sheet from "./Sheet.svelte";

  let sheet = $state<Sheet>();
  let keys = $state<KeyInfo[]>([]);
  let selected = $state<KeyInfo | null>(null);
  let mode = $state<"view" | "new" | "install">("view");

  // new key
  let name = $state("terrust_ed25519");
  let comment = $state("");
  let passphrase = $state("");
  let creating = $state(false);

  // install
  let targets = $state<string[]>([]);
  let switchAuth = $state(true);
  let installing = $state(false);
  let results = $state<Record<string, string>>({});

  async function load() {
    keys = await api.keysList().catch((e) => (toast(e), []));
    if (!selected && keys.length) selected = keys[0];
  }
  onMount(load);

  async function create() {
    creating = true;
    try {
      const key = await api.keysGenerate(name, comment || `terrust@${navigator.platform}`, passphrase);
      await load();
      selected = keys.find((k) => k.name === key.name) ?? key;
      passphrase = "";
      mode = "view";
      toast(`Created ~/.ssh/${key.name}`, true);
    } catch (e) {
      toast(e);
    } finally {
      creating = false;
    }
  }

  // Appends the key to ~/.ssh/authorized_keys once, fixing permissions on the way.
  const INSTALL =
    "umask 077; mkdir -p ~/.ssh && touch ~/.ssh/authorized_keys && chmod 700 ~/.ssh && chmod 600 ~/.ssh/authorized_keys; " +
    "read -r key; grep -qxF \"$key\" ~/.ssh/authorized_keys || printf '%s\\n' \"$key\" >> ~/.ssh/authorized_keys; echo installed";

  async function install() {
    if (!selected) return;
    installing = true;
    results = {};
    const key = selected;
    await Promise.all(
      targets.map(async (id) => {
        const profile = ui.profiles.find((p) => p.id === id)!;
        const host = new Host(id);
        try {
          const out = await host.ok(INSTALL, { input: key.public + "\n" });
          if (!out.includes("installed")) throw new Error(out);
          if (switchAuth) await switchToKey(profile, key);
          results[id] = "ok";
        } catch (e) {
          results[id] = String(e).replace(/^Error:\s*/, "");
        } finally {
          host.close();
        }
      }),
    );
    installing = false;
    const failed = Object.values(results).filter((r) => r !== "ok").length;
    toast(failed ? `Installed on ${targets.length - failed} of ${targets.length} servers` : `Installed on ${targets.length} servers`, !failed);
  }

  /** Point the connection at the key. Its saved password (if any) stays, for sudo. */
  async function switchToKey(p: Profile, key: KeyInfo) {
    await api.profileSave({
      id: p.id, name: p.name, group: p.group, host: p.host, port: p.port, username: p.username,
      auth: "key", keyPath: key.path, sudo: p.sudo, sudoUser: p.sudoUser, jumpId: p.jumpId,
      forwards: p.forwards, watch: p.watch, password: null, passphrase: null,
    });
  }

  const byProject = $derived.by(() => {
    const groups = new Map<string, Profile[]>();
    for (const p of ui.profiles) groups.set(p.group || "No project", [...(groups.get(p.group || "No project") ?? []), p]);
    return [...groups.entries()].sort(([a], [b]) => a.localeCompare(b));
  });
</script>

<Sheet bind:this={sheet} title="SSH Keys" width={820} onclose={() => (ui.keysOpen = false)}>
  <div class="layout">
    <div class="list">
      {#each keys as k (k.path)}
        <button class="item" class:on={selected?.path === k.path && mode !== "new"} onclick={() => { selected = k; mode = "view"; }}>
          <Icon name="key" size={13} /><span>{k.name}</span>{#if k.encrypted}<Icon name="lock" size={11} />{/if}
        </button>
      {:else}
        <p class="empty">No key pairs in ~/.ssh yet.</p>
      {/each}
      <button class="add" onclick={() => (mode = "new")}><Icon name="plus" size={13} /> New Key</button>
    </div>

    <div class="detail">
      {#if mode === "new"}
        <h3>New Ed25519 key</h3>
        <div class="form">
          <label for="k-name">File name</label>
          <div class="row"><span class="dim mono">~/.ssh/</span><input id="k-name" class="field mono" bind:value={name} spellcheck="false" /></div>
          <label for="k-comment">Comment</label>
          <input id="k-comment" class="field" bind:value={comment} placeholder="e.g. laptop of …" spellcheck="false" />
          <label for="k-pass">Passphrase</label>
          <input id="k-pass" class="field" type="password" bind:value={passphrase} placeholder="Optional — protects the key file" />
        </div>
        <p class="hint">Ed25519 keys are short, fast and supported by every current OpenSSH server.</p>
        <div class="actions"><button class="btn" onclick={() => (mode = "view")}>Cancel</button><button class="btn primary" disabled={creating || !name.trim()} onclick={create}>{creating ? "Creating…" : "Create Key"}</button></div>
      {:else if selected && mode === "view"}
        <h3>{selected.name}</h3>
        <dl>
          <dt>Type</dt><dd>{selected.algorithm}{selected.encrypted ? " · passphrase protected" : ""}</dd>
          <dt>Fingerprint</dt><dd class="mono">{selected.fingerprint}</dd>
          <dt>File</dt><dd class="mono">{selected.path}</dd>
        </dl>
        <label class="lbl" for="k-pub">Public key</label>
        <textarea id="k-pub" class="field mono pub" readonly rows="3" value={selected.public}></textarea>
        <div class="actions">
          <button class="btn" onclick={() => { navigator.clipboard.writeText(selected!.public); toast("Public key copied", true); }}><Icon name="copy" size={12} /> Copy</button>
          <button class="btn primary" onclick={() => { mode = "install"; results = {}; }}>Install on Servers…</button>
        </div>
      {:else if selected && mode === "install"}
        <h3>Install {selected.name} on servers</h3>
        <p class="hint">Adds the public key to <code>~/.ssh/authorized_keys</code> of the login user on each server, using the connection you already have.</p>
        <div class="targets">
          {#each byProject as [group, list]}
            <div class="group">{group}</div>
            {#each list as p (p.id)}
              <label class="target">
                <input type="checkbox" bind:group={targets} value={p.id} />
                <span>{profileLabel(p)} <span class="dim">{p.username}@{p.host}</span></span>
                {#if results[p.id] === "ok"}<span class="sv-pill tone-good">done</span>
                {:else if results[p.id]}<span class="sv-pill tone-bad" title={results[p.id]}>failed</span>{/if}
              </label>
            {/each}
          {/each}
        </div>
        <label class="check"><input type="checkbox" bind:checked={switchAuth} /> Then sign in to these servers with this key (a saved password is kept for sudo)</label>
        <div class="actions"><button class="btn" onclick={() => (mode = "view")}>Back</button><button class="btn primary" disabled={installing || !targets.length} onclick={install}>{installing ? "Installing…" : `Install on ${targets.length}`}</button></div>
      {:else}
        <p class="empty">Create a key to sign in without passwords.</p>
      {/if}
    </div>
  </div>

  {#snippet footer()}
    <div class="grow"></div>
    <button class="btn primary" onclick={() => sheet?.close()}>Done</button>
  {/snippet}
</Sheet>

<style>
  .layout {
    display: grid;
    grid-template-columns: 210px minmax(0, 1fr);
    gap: 16px;
    min-height: 320px;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 4px;
    border-radius: 10px;
    background: var(--control);
  }
  .item,
  .add {
    display: flex;
    align-items: center;
    gap: 7px;
    height: 28px;
    padding: 0 8px;
    border-radius: 6px;
    text-align: left;
    color: var(--text-2);
  }
  .item span {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
  }
  .item:hover,
  .add:hover {
    background: var(--control-hover);
  }
  .item.on {
    background: var(--accent);
    color: #fff;
  }
  .item.on span {
    color: #fff;
  }
  .add {
    margin-top: auto;
  }
  .detail h3 {
    margin: 0 0 10px;
    font-size: 14px;
  }
  dl {
    display: grid;
    grid-template-columns: 90px 1fr;
    gap: 6px 10px;
    margin: 0 0 12px;
    font-size: 12px;
  }
  dt {
    color: var(--text-2);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .lbl {
    font-size: 12px;
    color: var(--text-2);
  }
  .pub {
    height: auto;
    margin-top: 4px;
    padding: 6px 8px;
    font-size: 11px;
    resize: none;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 12px;
  }
  .form {
    display: grid;
    grid-template-columns: 90px 1fr;
    gap: 8px 10px;
    align-items: center;
  }
  .form label {
    color: var(--text-2);
    text-align: right;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .dim {
    color: var(--text-3);
    font-size: 12px;
  }
  .hint {
    font-size: 12px;
    color: var(--text-3);
    line-height: 1.45;
  }
  code {
    font-family: var(--font-mono);
    font-size: 11px;
  }
  .targets {
    max-height: 230px;
    overflow: auto;
    padding: 4px 8px;
    border-radius: 10px;
    background: var(--control);
  }
  .group {
    margin: 8px 0 2px;
    font-size: 11px;
    font-weight: 600;
    color: var(--text-3);
  }
  .target {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 3px 0;
  }
  .target span:first-of-type {
    flex: 1;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 7px;
    margin-top: 10px;
    font-size: 12px;
  }
  input[type="checkbox"] {
    accent-color: var(--accent);
    margin: 0;
  }
  .empty {
    color: var(--text-3);
    font-size: 12px;
    margin: 8px;
  }
</style>
