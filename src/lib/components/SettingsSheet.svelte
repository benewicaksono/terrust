<script lang="ts">
  import { documentDir, join } from "@tauri-apps/api/path";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api } from "../api";
  import { inputDialog, MAX_TRANSPARENCY, saveSettings, setTheme, toast, ui, type ThemeChoice } from "../state.svelte";
  import { darkThemes, lightThemes, type Theme } from "../themes";
  import Icon from "./Icon.svelte";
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

  const sections = [
    { id: "general", label: "General", icon: "gear" },
    { id: "appearance", label: "Appearance", icon: "moon" },
    { id: "alerts", label: "Alerts", icon: "bell" },
    { id: "security", label: "Security & Backup", icon: "lock" },
  ] as const;
  type Section = (typeof sections)[number]["id"];
  let section = $state<Section>((sessionStorage.getItem("settingsSection") as Section) || "general");
  $effect(() => sessionStorage.setItem("settingsSection", section));

  // ---- appearance ----
  const looks = [
    { dark: true, label: "Dark theme", list: darkThemes },
    { dark: false, label: "Light theme", list: lightThemes },
  ];
  const chosen = (dark: boolean) => (dark ? ui.settings.darkTheme : ui.settings.lightTheme);

  function choose(dark: boolean, theme: Theme) {
    saveSettings(dark ? { darkTheme: theme.id } : { lightTheme: theme.id });
    // Show what was picked, unless the system decides between dark and light.
    if (ui.theme !== "system" && ui.dark !== dark) setTheme(dark ? "dark" : "light");
  }

  const canBlur = navigator.userAgent.includes("Windows");
  const clear = $derived(ui.settings.transparency > 0);
</script>

<Sheet bind:this={sheet} title="Settings" width={760} height={580} onclose={() => (ui.settingsOpen = false)}>
  <div class="layout">
    <nav aria-label="Settings">
      {#each sections as item (item.id)}
        <button class:on={section === item.id} aria-current={section === item.id} onclick={() => (section = item.id)}>
          <Icon name={item.icon} size={14} />{item.label}
        </button>
      {/each}
    </nav>
    <div class="page">
      {#if section === "general"}
        <div class="form">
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
        </div>
      {:else if section === "appearance"}
        <div class="form">
          <span class="label">Mode</span>
          <div class="segmented" role="radiogroup" aria-label="Mode">
            <div class="thumb" style:transform="translateX({themes.findIndex((t) => t.id === ui.theme) * 100}%)"></div>
            {#each themes as t}
              <button role="radio" aria-checked={ui.theme === t.id} class:on={ui.theme === t.id} onclick={() => setTheme(t.id)}>{t.label}</button>
            {/each}
          </div>

          {#each looks as look (look.label)}
            <span class="label top">{look.label}</span>
            <div class="swatches" role="radiogroup" aria-label={look.label}>
              {#each look.list as t (t.id)}
                <button class="swatch" class:on={chosen(look.dark) === t.id} role="radio" aria-checked={chosen(look.dark) === t.id} onclick={() => choose(look.dark, t)}>
                  <span class="mini" class:dark={look.dark} style:background={t.window}>
                    <span class="side" style:background={t.sidebar}><i style:background={t.accent}></i><i></i><i></i></span>
                    <span class="main"><span class="bar" style:background={t.chrome}></span><i></i><i class="short"></i></span>
                  </span>
                  {t.name}
                </button>
              {/each}
            </div>
          {/each}

          <div class="rule"></div>

          <label class="label" for="s-clear">Transparency</label>
          <div class="split">
            <input id="s-clear" type="range" min="0" max={MAX_TRANSPARENCY} step="5" value={ui.settings.transparency}
              oninput={(e) => saveSettings({ transparency: Number(e.currentTarget.value) })} />
            <span class="value mono">{clear ? `${ui.settings.transparency}%` : "Off"}</span>
          </div>
          <span></span>
          <p class="hint">Lets the desktop show through the window. Menus and sheets like this one stay solid.</p>

          {#if canBlur}
            <span class="label">Blur</span>
            <div class="split" class:off={!clear}>
              <button class="switch" class:on={ui.settings.blur} role="switch" aria-checked={ui.settings.blur} aria-label="Blur what shows through" disabled={!clear}
                onclick={() => saveSettings({ blur: !ui.settings.blur })}><span></span></button>
              <input type="range" min="10" max="100" step="5" value={ui.settings.blurLevel} aria-label="Blur strength" disabled={!clear || !ui.settings.blur}
                oninput={(e) => saveSettings({ blurLevel: Number(e.currentTarget.value) })} />
              <span class="value mono">{ui.settings.blur ? `${ui.settings.blurLevel}%` : "Off"}</span>
            </div>
            <span></span>
            <p class="hint">{clear ? "At 100% only a frosted picture of what is behind shows; lower levels keep some of its detail." : "Turn up the transparency to use blur."}</p>
          {/if}
        </div>
      {:else if section === "alerts"}
        <div class="form">
          <span class="label">Checks</span>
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
        </div>
      {:else}
        <div class="form">
          <span class="label top">Master password</span>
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
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 168px minmax(0, 1fr);
    gap: 20px;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 4px;
    border-radius: 10px;
    background: var(--control);
  }
  nav button {
    height: 30px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 9px;
    border-radius: 7px;
    color: var(--text-2);
    text-align: left;
    white-space: nowrap;
  }
  nav button:hover {
    background: var(--control-hover);
  }
  nav button.on {
    background: var(--accent);
    color: var(--on-accent);
  }
  .page {
    min-height: 0;
    overflow-y: auto;
    margin: -4px -10px -4px -4px;
    padding: 4px 10px 4px 4px;
  }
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
  .label.top {
    align-self: start;
    line-height: 28px;
  }
  .swatches {
    display: grid;
    grid-template-columns: repeat(6, minmax(0, 1fr));
    gap: 9px;
  }
  .swatch {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    color: var(--text-2);
    border-radius: 9px;
  }
  .swatch.on {
    color: var(--text);
    font-weight: 600;
  }
  .mini {
    width: 100%;
    height: 46px;
    display: flex;
    overflow: hidden;
    border-radius: 8px;
    box-shadow: 0 0 0 1px var(--border);
    transition: box-shadow 0.15s;
  }
  .swatch:hover .mini {
    box-shadow: 0 0 0 1px var(--text-3);
  }
  .swatch.on .mini {
    box-shadow: 0 0 0 2px var(--bg-elevated), 0 0 0 4px var(--accent);
  }
  .mini i {
    display: block;
    height: 4px;
    border-radius: 2px;
    background: rgba(0, 0, 0, 0.22);
  }
  .mini.dark i {
    background: rgba(255, 255, 255, 0.24);
  }
  .mini .side {
    width: 34%;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 9px 4px;
  }
  .mini .main {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .mini .main i {
    margin: 0 6px;
  }
  .mini .main .short {
    width: 40%;
  }
  .mini .bar {
    height: 12px;
    margin-bottom: 2px;
  }
  .off {
    opacity: 0.5;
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
    min-width: 0;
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
