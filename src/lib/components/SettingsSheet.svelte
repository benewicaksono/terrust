<script lang="ts">
  import { documentDir, join } from "@tauri-apps/api/path";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api } from "../api";
  import { inputDialog, saveSettings, setTheme, toast, ui, type ThemeChoice } from "../state.svelte";
  import Sheet from "./Sheet.svelte";

  function alertsChanged(patch: { alertMinutes?: number; alertDisk?: number }) {
    saveSettings(patch);
    api.alertsConfigure(ui.settings.alertMinutes, ui.settings.alertDisk).catch(toast);
  }

  // ---- master password ----
  let pwOpen = $state(false);
  let current = $state("");
  let next = $state("");
  let again = $state("");

  async function savePassword(remove = false) {
    if (!remove && next !== again) {
      toast("The two new passwords don’t match.");
      return;
    }
    try {
      await api.lockSet(current, remove ? "" : next);
      ui.lock = await api.lockStatus();
      toast(remove ? "Master password removed" : ui.lock.enabled ? "Master password saved" : "Done", true);
      pwOpen = false;
      current = next = again = "";
    } catch (e) {
      toast(e);
    }
  }

  // ---- backup ----
  async function askPassword(title: string, message: string) {
    return inputDialog({ title, message, password: true, placeholder: "Backup password", confirm: "Continue", icon: "lock" });
  }

  async function exportBackup() {
    const password = await askPassword("Protect the backup", "Saved passwords are included, so the file is encrypted with this password. You need it to restore.");
    if (!password) return;
    const dir = await documentDir().catch(() => "");
    const name = `terrust-backup-${new Date().toISOString().slice(0, 10)}.terrust`;
    const path = await save({ title: "Save backup", defaultPath: dir ? await join(dir, name) : name, filters: [{ name: "Terrust backup", extensions: ["terrust"] }] });
    if (!path) return;
    try {
      const n = await api.backupExport(path, password);
      toast(`Backed up ${n} connections`, true);
    } catch (e) {
      toast(e);
    }
  }

  async function importBackup() {
    const path = await open({ title: "Restore from backup", multiple: false, filters: [{ name: "Terrust backup", extensions: ["terrust", "json"] }] });
    if (typeof path !== "string") return;
    const password = await askPassword("Backup password", "Enter the password the backup was saved with.");
    if (!password) return;
    try {
      const r = await api.backupImport(path, password);
      toast(`Restored: ${r.added} new and ${r.updated} updated connections, ${r.snippets} snippets`, true);
    } catch (e) {
      toast(e);
    }
  }

  let sheet = $state<Sheet>();
  const themes: { id: ThemeChoice; label: string }[] = [
    { id: "dark", label: "Dark" },
    { id: "light", label: "Light" },
    { id: "system", label: "Auto" },
  ];
</script>

<Sheet bind:this={sheet} title="Settings" width={560} onclose={() => (ui.settingsOpen = false)}>
  <div class="form">
    <span class="label">Appearance</span>
    <div class="segmented three" role="radiogroup" aria-label="Appearance">
      <div class="thumb" style:transform="translateX({themes.findIndex((t) => t.id === ui.theme) * 100}%)"></div>
      {#each themes as t}
        <button role="radio" aria-checked={ui.theme === t.id} class:on={ui.theme === t.id} onclick={() => setTheme(t.id)}>{t.label}</button>
      {/each}
    </div>

    <div class="rule"></div>

    <label class="label" for="s-font">Terminal text</label>
    <div class="split">
      <input id="s-font" type="range" min="9" max="24" step="1" value={ui.settings.fontSize}
        oninput={(e) => saveSettings({ fontSize: Number(e.currentTarget.value) })} />
      <span class="value mono">{ui.settings.fontSize} pt</span>
    </div>
    <span></span>
    <p class="hint">Also Ctrl + / Ctrl − / Ctrl 0, or Ctrl + mouse wheel over a terminal.</p>

    <span class="label">Mouse</span>
    <label class="check"><input type="checkbox" checked={ui.settings.clickMoves} onchange={(e) => saveSettings({ clickMoves: e.currentTarget.checked })} />
      Click moves the cursor in nano and other editors</label>

    <span class="label">On launch</span>
    <label class="check"><input type="checkbox" checked={ui.settings.restoreTabs} onchange={(e) => saveSettings({ restoreTabs: e.currentTarget.checked })} />
      Reopen the tabs from last time</label>

    <div class="rule"></div>

    <label class="label" for="s-editor">External editor</label>
    <input id="s-editor" class="field mono" value={ui.settings.editor} placeholder="Automatic (VS Code, else Notepad)" spellcheck="false"
      onchange={(e) => saveSettings({ editor: e.currentTarget.value.trim() })} />
    <span></span>
    <p class="hint">For “Edit in External Editor”; “Edit” uses the built-in editor. A command such as <code>code</code>, <code>notepad++</code>
      or <code>"C:\Program Files\Sublime Text\subl.exe"</code>. Saving the file uploads it back to the server.</p>

    <span class="label">Keyboard</span>
    <label class="check"><input type="checkbox" checked={ui.settings.tabKeys} onchange={(e) => saveSettings({ tabKeys: e.currentTarget.checked })} />
      Ctrl+T opens and Ctrl+W closes tabs</label>
    <span></span>
    <p class="hint">Turn off to send Ctrl+T and Ctrl+W to the shell (in bash Ctrl+W deletes the previous word). Ctrl+Shift+T / Ctrl+Shift+W always work.</p>

    <div class="rule"></div>

    <span class="label">Alerts</span>
    <div class="split">
      Check every
      <select class="field small" value={ui.settings.alertMinutes} onchange={(e) => alertsChanged({ alertMinutes: Number(e.currentTarget.value) })}>
        {#each [1, 2, 5, 10, 15, 30, 60] as m}<option value={m}>{m} min</option>{/each}
      </select>
      · warn at
      <select class="field small" value={ui.settings.alertDisk} onchange={(e) => alertsChanged({ alertDisk: Number(e.currentTarget.value) })}>
        {#each [75, 80, 85, 90, 95] as p}<option value={p}>{p}% disk</option>{/each}
      </select>
    </div>
    <span></span>
    <p class="hint">Applies to servers marked “Watch for problems” (right-click a server). Notifications appear even when Terrust is in the tray.</p>

    <div class="rule"></div>

    <span class="label">Security</span>
    <div class="stack">
      <div class="split">
        <button class="btn" onclick={() => (pwOpen = !pwOpen)}>{ui.lock.enabled ? "Change Master Password…" : "Set Master Password…"}</button>
        {#if ui.lock.enabled}<button class="btn quiet" onclick={() => api.lockNow()}>Lock Now</button>{/if}
      </div>
      {#if pwOpen}
        <div class="pw">
          {#if ui.lock.enabled}<input class="field" type="password" bind:value={current} placeholder="Current master password" />{/if}
          <input class="field" type="password" bind:value={next} placeholder="New master password (6+ characters)" />
          <input class="field" type="password" bind:value={again} placeholder="New password again" />
          <div class="split">
            <button class="btn primary" disabled={next.length < 6} onclick={() => savePassword()}>Save</button>
            {#if ui.lock.enabled}<button class="btn quiet danger-text" disabled={!current} onclick={() => savePassword(true)}>Remove Password</button>{/if}
          </div>
        </div>
      {/if}
      <p class="hint">Asked for when Terrust starts. If you forget it, delete <code>%APPDATA%\terrust\lock.json</code> — your connections are not encrypted by it.</p>
    </div>
    {#if ui.lock.enabled}
      <span class="label">Auto-lock</span>
      <select class="field small" value={ui.settings.autoLock} onchange={(e) => saveSettings({ autoLock: Number(e.currentTarget.value) })}>
        <option value={0}>Never</option>
        {#each [5, 10, 15, 30, 60] as m}<option value={m}>After {m} minutes idle</option>{/each}
      </select>
    {/if}

    <span class="label">Backup</span>
    <div class="split">
      <button class="btn" onclick={exportBackup}>Export…</button>
      <button class="btn" onclick={importBackup}>Restore…</button>
      <button class="btn quiet" onclick={() => { ui.settingsOpen = false; ui.keysOpen = true; }}>SSH Keys…</button>
    </div>
    <span></span>
    <p class="hint">An encrypted file with your connections, projects, snippets, trusted host keys and saved passwords — to move to another computer.</p>
  </div>

  {#snippet footer()}
    <div class="grow"></div>
    <button class="btn primary" onclick={() => sheet?.close()}>Done</button>
  {/snippet}
</Sheet>

<style>
  .form {
    display: grid;
    grid-template-columns: 110px 1fr;
    gap: 10px 12px;
    align-items: center;
  }
  .label {
    text-align: right;
    color: var(--text-2);
  }
  .rule {
    grid-column: 1 / -1;
    height: 0.5px;
    margin: 4px 0;
    background: var(--separator);
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .pw {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px;
    border-radius: 10px;
    background: var(--control);
  }
  .field.small {
    width: auto;
    height: 26px;
    padding: 0 6px;
  }
  select.field option {
    background: var(--bg-elevated);
  }
  .danger-text {
    color: var(--red) !important;
  }
  .split {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  input[type="range"] {
    flex: 1;
    accent-color: var(--accent);
  }
  .value {
    width: 44px;
    text-align: right;
    color: var(--text-2);
    font-size: 12px;
  }
  .hint {
    margin: -4px 0 0;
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
  .check {
    display: flex;
    align-items: center;
    gap: 7px;
  }
  .check input {
    accent-color: var(--accent);
    margin: 0;
  }
  .segmented {
    position: relative;
    display: grid;
    grid-template-columns: repeat(3, 1fr);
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
    width: calc((100% - 4px) / 3);
    border-radius: 6px;
    background: var(--control-active);
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.25), inset 0 0.5px 0 rgba(255, 255, 255, 0.12);
    transition: transform 0.3s var(--ease);
  }
</style>
