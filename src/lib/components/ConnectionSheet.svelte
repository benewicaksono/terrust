<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type Forward, type Profile, type ProfileInput } from "../api";
  import { takeFocus } from "../focus";
  import { allProjects, deleteProfile, openTerminal, profileLabel, toast, ui } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { profile, group: startGroup = "" }: { profile: Profile | null; group?: string } = $props();

  // svelte-ignore state_referenced_locally
  const editing = profile;
  let name = $state(editing?.name ?? "");
  // svelte-ignore state_referenced_locally
  let group = $state(editing?.group ?? startGroup);
  let host = $state(editing?.host ?? "");
  let port = $state(editing?.port ?? 22);
  let username = $state(editing?.username ?? "");
  let auth = $state<"password" | "key">(editing?.auth ?? "password");
  let keyPath = $state(editing?.keyPath ?? "");
  let sudo = $state(editing?.sudo ?? false);
  let sudoUser = $state(editing?.sudoUser ?? "");
  let jumpId = $state(editing?.jumpId ?? "");
  let watch = $state(editing?.watch ?? false);
  let forwards = $state<Forward[]>(editing ? editing.forwards.map((f) => ({ ...f })) : []);
  let password = $state("");
  let passphrase = $state("");
  let remember = $state(editing ? editing.hasPassword : true);
  let saving = $state(false);
  let closing = $state(false);

  const groups = $derived(allProjects());
  // Any other connection can be the jump host, except ones that jump through this one.
  const jumpChoices = $derived(
    ui.profiles
      .filter((p) => p.id !== editing?.id && p.jumpId !== editing?.id)
      .sort((a, b) => profileLabel(a).localeCompare(profileLabel(b))),
  );
  const forwardsValid = $derived(forwards.every((f) => f.localPort > 0 && f.localPort < 65536 && f.remotePort > 0 && f.remotePort < 65536));

  function addForward() {
    forwards.push({ id: "", label: "", localPort: 0, remoteHost: "127.0.0.1", remotePort: 0, auto: false });
  }
  const valid = $derived(host.trim() !== "" && username.trim() !== "" && (auth === "password" || keyPath.trim() !== "") && forwardsValid);

  function close() {
    closing = true;
    setTimeout(() => (ui.sheet = null), 170);
  }

  async function chooseKey() {
    const picked = await open({ title: "Choose a private key", multiple: false, directory: false });
    if (typeof picked === "string") keyPath = picked;
  }

  async function save(connect: boolean) {
    if (!valid || saving) return;
    saving = true;
    const input: ProfileInput = {
      id: editing?.id ?? null,
      name, group, host, username, auth, keyPath, sudo, sudoUser, jumpId, watch,
      forwards: forwards.map((f) => ({ ...f, localPort: Number(f.localPort), remotePort: Number(f.remotePort) })),
      port: Number(port) || 22,
      // null keeps what is stored, "" removes it.
      password: auth !== "password" || !remember ? "" : password ? password : null,
      passphrase: auth !== "key" ? "" : passphrase ? passphrase : null,
    };
    try {
      const saved = await api.profileSave(input);
      close();
      if (connect) openTerminal(saved);
    } catch (e) {
      toast(e);
    } finally {
      saving = false;
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      close();
    } else if (e.key === "Enter" && (e.target as HTMLElement).tagName === "INPUT") {
      save(!editing);
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" class:closing onmousedown={(e) => e.target === e.currentTarget && close()} onkeydown={onKeydown}>
  <div class="sheet" use:takeFocus tabindex="-1" role="dialog" aria-modal="true" aria-label={editing ? "Edit connection" : "New connection"}>
    <h2>{editing ? "Edit Connection" : "New Connection"}</h2>

    <div class="form">
      <label for="c-name">Name</label>
      <!-- svelte-ignore a11y_autofocus -->
      <input id="c-name" class="field" bind:value={name} placeholder={host ? `${username || "user"}@${host}` : "Optional"} autofocus spellcheck="false" />

      <label for="c-group">Project</label>
      <input id="c-group" class="field" bind:value={group} placeholder="Optional — use / for sub-projects, e.g. Client A/Staging" list="c-groups" spellcheck="false" />
      <datalist id="c-groups">{#each groups as g}<option value={g}></option>{/each}</datalist>

      <div class="rule"></div>

      <label for="c-host">Host</label>
      <div class="split">
        <input id="c-host" class="field mono" bind:value={host} placeholder="203.0.113.10 or example.com" spellcheck="false" />
        <span class="port-label">Port</span>
        <input class="field mono port" bind:value={port} type="number" min="1" max="65535" aria-label="Port" />
      </div>

      <label for="c-user">Username</label>
      <input id="c-user" class="field mono" bind:value={username} placeholder="root" spellcheck="false" autocapitalize="off" />

      <span class="label">Sign in with</span>
      <div class="segmented" role="radiogroup" aria-label="Sign in with">
        <div class="thumb" class:right={auth === "key"}></div>
        <button role="radio" aria-checked={auth === "password"} class:on={auth === "password"} onclick={() => (auth = "password")}>Password</button>
        <button role="radio" aria-checked={auth === "key"} class:on={auth === "key"} onclick={() => (auth = "key")}>Private Key</button>
      </div>

      {#if auth === "password"}
        <label for="c-pass">Password</label>
        <div class="stack">
          <input id="c-pass" class="field" type="password" bind:value={password} disabled={!remember}
            placeholder={!remember ? "Asked for each time" : editing?.hasPassword ? "Saved — leave empty to keep" : ""} />
          <label class="check"><input type="checkbox" bind:checked={remember} /> Remember in this computer’s credential store</label>
        </div>
      {:else}
        <label for="c-key">Key file</label>
        <div class="split">
          <input id="c-key" class="field mono" bind:value={keyPath} placeholder="~/.ssh/id_ed25519" spellcheck="false" />
          <button class="btn" onclick={chooseKey}>Choose…</button>
        </div>
        <label for="c-phrase">Passphrase</label>
        <input id="c-phrase" class="field" type="password" bind:value={passphrase}
          placeholder={editing?.hasPassphrase ? "Saved — leave empty to keep" : "If the key has one"} />
      {/if}

      <div class="rule"></div>

      <label for="c-jump">Connect via</label>
      <div class="stack">
        <select id="c-jump" class="field" bind:value={jumpId}>
          <option value="">Direct connection</option>
          {#each jumpChoices as p (p.id)}<option value={p.id}>{profileLabel(p)} — {p.username}@{p.host}</option>{/each}
        </select>
        {#if jumpId}<p class="hint">Reaches this server through the jump host, like <code>ssh -J</code>.</p>{/if}
      </div>

      <span class="label">Tunnels</span>
      <div class="stack">
        {#each forwards as f, i (i)}
          <div class="forward">
            <input class="field mono lp" type="number" min="1" max="65535" placeholder="Local" bind:value={f.localPort} aria-label="Local port" />
            <span class="arrow">→</span>
            <input class="field mono rh" placeholder="127.0.0.1" bind:value={f.remoteHost} aria-label="Remote host" spellcheck="false" />
            <span class="colon">:</span>
            <input class="field mono rp" type="number" min="1" max="65535" placeholder="Port" bind:value={f.remotePort} aria-label="Remote port" />
            <label class="auto" title="Start this tunnel whenever a terminal to this server opens"><input type="checkbox" bind:checked={f.auto} /> Auto</label>
            <button class="icon-btn" aria-label="Remove tunnel" title="Remove" onclick={() => forwards.splice(i, 1)}><Icon name="close" size={11} /></button>
          </div>
        {/each}
        <button class="btn quiet add-forward" onclick={addForward}><Icon name="plus" size={12} /> Add Port Forward</button>
        {#if forwards.length}
          <p class="hint">localhost:<i>local</i> on this computer reaches <i>host:port</i> as seen from the server — e.g. 5433 → 127.0.0.1:5432 for a database. Start and stop tunnels from the server’s right-click menu.</p>
        {/if}
      </div>

      <div class="rule"></div>

      <span class="label">Alerts</span>
      <label class="check"><input type="checkbox" bind:checked={watch} /> Watch for problems — notify me about failed services, full disks or if it stops answering</label>

      <span class="label">sudo</span>
      <div class="stack">
        <div class="split">
          <button class="switch" class:on={sudo} role="switch" aria-checked={sudo} aria-label="Switch user with sudo after login" onclick={() => (sudo = !sudo)}><span></span></button>
          <span class="switch-text">Switch user after login</span>
          {#if sudo}
            <input class="field mono sudo-user" bind:value={sudoUser} placeholder="root" aria-label="User to switch to" spellcheck="false" />
          {/if}
        </div>
        <p class="hint">
          Runs <code>sudo -su {sudoUser.trim() || "root"}</code> when a terminal opens, and browses and transfers files as that user.
        </p>
      </div>
    </div>

    <footer>
      {#if editing}
        <button class="btn quiet delete" onclick={() => { close(); deleteProfile(editing); }}><Icon name="trash" size={13} /> Delete</button>
      {/if}
      <div class="grow"></div>
      <button class="btn" onclick={close}>Cancel</button>
      {#if editing}
        <button class="btn primary" disabled={!valid || saving} onclick={() => save(false)}>Save</button>
      {:else}
        <button class="btn" disabled={!valid || saving} onclick={() => save(false)}>Save</button>
        <button class="btn primary" disabled={!valid || saving} onclick={() => save(true)}>Connect</button>
      {/if}
    </footer>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: grid;
    place-items: center;
    background: var(--backdrop);
    animation: fade 0.2s ease-out;
  }
  .sheet {
    outline: none;
    width: 600px;
    max-width: calc(100vw - 40px);
    max-height: calc(100vh - 40px);
    display: flex;
    flex-direction: column;
    border-radius: 14px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    animation: sheet-in 0.34s var(--ease-pop);
  }
  .backdrop.closing {
    opacity: 0;
    transition: opacity 0.17s ease-in;
  }
  .backdrop.closing .sheet {
    transform: scale(0.96);
    transition: transform 0.17s ease-in;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes sheet-in {
    from {
      opacity: 0;
      transform: scale(0.92) translateY(10px);
    }
  }

  h2 {
    margin: 0;
    padding: 18px 22px 6px;
    font-size: 15px;
    font-weight: 650;
  }
  .form {
    display: grid;
    grid-template-columns: 96px minmax(0, 1fr);
    gap: 10px 12px;
    align-items: center;
    padding: 12px 22px 18px;
    overflow-y: auto;
  }
  .form > label:not(.check),
  .label {
    text-align: right;
    color: var(--text-2);
    align-self: start;
    line-height: 28px;
  }
  .rule {
    grid-column: 1 / -1;
    height: 0.5px;
    margin: 4px 0;
    background: var(--separator);
  }
  .split {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 7px;
    min-width: 0;
  }
  .port-label {
    color: var(--text-2);
  }
  .port {
    width: 70px;
    flex: none;
  }
  .port::-webkit-inner-spin-button {
    display: none;
  }
  .field:disabled {
    opacity: 0.5;
  }

  .segmented {
    position: relative;
    display: grid;
    grid-template-columns: 1fr 1fr;
    height: 28px;
    padding: 2px;
    border-radius: 8px;
    background: var(--control);
  }
  .segmented button {
    position: relative;
    border-radius: 6px;
    color: var(--text-2);
    font-weight: 500;
    transition: color 0.2s;
  }
  .segmented button.on {
    color: var(--text);
  }
  .thumb {
    position: absolute;
    top: 2px;
    bottom: 2px;
    left: 2px;
    width: calc(50% - 2px);
    border-radius: 6px;
    background: var(--control-active);
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.25), inset 0 0.5px 0 rgba(255, 255, 255, 0.12);
    transition: transform 0.3s var(--ease);
  }
  .thumb.right {
    transform: translateX(100%);
  }

  .check {
    display: flex;
    align-items: center;
    gap: 7px;
    min-height: 28px;
    color: var(--text-2);
    font-size: 12px;
    line-height: 1.45;
  }
  .stack .check {
    min-height: 0;
  }
  .check input {
    flex: none;
    accent-color: var(--accent);
    margin: 0;
  }

  .switch {
    width: 36px;
    height: 22px;
    flex: none;
    border-radius: 11px;
    background: var(--control-active);
    transition: background 0.25s;
  }
  .switch span {
    display: block;
    width: 18px;
    height: 18px;
    margin: 2px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.35);
    transition: transform 0.28s var(--ease);
  }
  .switch.on {
    background: var(--green);
  }
  .switch.on span {
    transform: translateX(14px);
  }
  .switch:active span {
    width: 21px;
  }
  .switch.on:active span {
    transform: translateX(11px);
  }
  .switch-text {
    flex: 1;
    white-space: nowrap;
  }
  .sudo-user {
    width: 120px;
    flex: none;
    animation: fade 0.2s ease-out;
  }
  .hint {
    margin: 0;
    font-size: 12px;
    line-height: 1.45;
    color: var(--text-3);
  }
  code {
    font-family: var(--font-mono);
    font-size: 11px;
    padding: 1px 4px;
    border-radius: 4px;
    background: var(--control);
    color: var(--text-2);
  }

  select.field {
    appearance: none;
    padding-right: 24px;
    background-image: linear-gradient(45deg, transparent 50%, var(--text-2) 50%), linear-gradient(135deg, var(--text-2) 50%, transparent 50%);
    background-position: calc(100% - 13px) 12px, calc(100% - 9px) 12px;
    background-size: 4px 4px;
    background-repeat: no-repeat;
  }
  select.field option {
    background: var(--bg-elevated);
  }
  .forward {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .forward .lp,
  .forward .rp {
    width: 64px;
    flex: none;
    padding: 0 6px;
  }
  .forward input[type="number"]::-webkit-inner-spin-button {
    display: none;
  }
  .forward .rh {
    flex: 1;
    min-width: 0;
  }
  .arrow,
  .colon {
    color: var(--text-3);
  }
  .auto {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    color: var(--text-2);
    white-space: nowrap;
  }
  .auto input {
    accent-color: var(--accent);
    margin: 0;
  }
  .forward .icon-btn {
    width: 24px;
    height: 24px;
  }
  .add-forward {
    align-self: flex-start;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 22px 18px;
    box-shadow: inset 0 0.5px 0 var(--separator);
  }
  .grow {
    flex: 1;
  }
  .delete {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 10px;
    color: var(--red);
  }
  .delete:hover {
    color: var(--red);
  }
  footer .btn:not(.quiet) {
    min-width: 76px;
  }
</style>
