<script lang="ts">
  import { slide } from "svelte/transition";
  import { api, type Profile } from "../api";
  import {
    allProjects, confirmDialog, deleteProfile, inputDialog, openFiles, openFleet, openServer, openServices, openTerminal,
    profileLabel, showMenu, toast, tunnelFor, ui, type MenuItem,
  } from "../state.svelte";
  import Icon from "./Icon.svelte";

  /** A project and what it holds. The root node has an empty path. */
  interface Node {
    name: string;
    path: string;
    folders: Node[];
    profiles: Profile[];
    count: number;
  }

  let query = $state("");
  let selected = $state<string | null>(null);
  let collapsed = $state<string[]>(JSON.parse(localStorage.getItem("collapsedProjects") ?? "[]"));

  const searching = $derived(query.trim() !== "");

  const tree = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const root: Node = { name: "", path: "", folders: [], profiles: [], count: 0 };
    const byPath = new Map<string, Node>([["", root]]);
    const ensure = (path: string): Node => {
      const existing = byPath.get(path);
      if (existing) return existing;
      const cut = path.lastIndexOf("/");
      const node: Node = { name: path.slice(cut + 1), path, folders: [], profiles: [], count: 0 };
      ensure(cut < 0 ? "" : path.slice(0, cut)).folders.push(node);
      byPath.set(path, node);
      return node;
    };
    allProjects().forEach(ensure);
    for (const p of ui.profiles) {
      if (q && ![p.name, p.host, p.username, p.group].some((s) => s.toLowerCase().includes(q))) continue;
      ensure(p.group).profiles.push(p);
    }
    const finish = (node: Node): number => {
      node.folders.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
      node.profiles.sort((a, b) => profileLabel(a).localeCompare(profileLabel(b), undefined, { numeric: true }));
      node.count = node.profiles.length + node.folders.reduce((sum, f) => sum + finish(f), 0);
      // While searching, projects without a match are left out.
      if (q) node.folders = node.folders.filter((f) => f.count > 0);
      return node.count;
    };
    finish(root);
    return root;
  });

  /** How many tabs in this window are connected to each server. */
  const openCount = $derived.by(() => {
    const counts: Record<string, number> = {};
    for (const t of ui.tabs) {
      const ids = t.kind === "term" ? t.panes.map((p) => p.profileId) : [t.profileId];
      for (const id of ids) if (id) counts[id] = (counts[id] ?? 0) + 1;
    }
    return counts;
  });

  const isOpen = (path: string) => searching || !collapsed.includes(path);

  function toggle(path: string) {
    collapsed = collapsed.includes(path) ? collapsed.filter((p) => p !== path) : [...collapsed, path];
    localStorage.setItem("collapsedProjects", JSON.stringify(collapsed));
  }

  function expand(path: string) {
    if (collapsed.includes(path)) toggle(path);
  }

  const parentOf = (path: string) => (path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "");
  const join = (parent: string, name: string) => (parent ? `${parent}/${name}` : name);

  // ---- project actions --------------------------------------------------------

  async function newProject(parent: string) {
    const name = await inputDialog({
      title: parent ? "New Sub-project" : "New Project",
      message: parent ? `Inside “${parent.replaceAll("/", " › ")}”` : "Projects keep related connections together.",
      placeholder: "Name",
      confirm: "Create",
    });
    const clean = name?.replaceAll("/", " ").trim();
    if (!clean) return;
    try {
      await api.folderCreate(join(parent, clean));
      if (parent) expand(parent);
    } catch (e) {
      toast(e);
    }
  }

  async function renameProject(node: Node) {
    const name = await inputDialog({ title: `Rename “${node.name}”`, value: node.name, confirm: "Rename" });
    const clean = name?.replaceAll("/", " ").trim();
    if (!clean || clean === node.name) return;
    await api.folderRename(node.path, join(parentOf(node.path), clean)).catch(toast);
  }

  async function deleteProject(node: Node) {
    const ok = await confirmDialog({
      title: `Delete the project “${node.name}”?`,
      message: node.count
        ? `Its ${node.count === 1 ? "connection is" : `${node.count} connections are`} kept and moved ${parentOf(node.path) ? `to “${parentOf(node.path).replaceAll("/", " › ")}”` : "to the top level"}.`
        : "The project is empty.",
      confirm: "Delete",
      danger: true,
    });
    if (ok) await api.folderDelete(node.path).catch(toast);
  }

  async function moveProfileDialog(p: Profile) {
    const target = await inputDialog({
      title: `Move “${profileLabel(p)}”`,
      message: "Choose a project, or type a new one. Use / for sub-projects. Leave empty for the top level.",
      value: p.group,
      placeholder: "Client A/Staging",
      options: allProjects(),
      allowEmpty: true,
      confirm: "Move",
    });
    if (target === null || target === p.group) return;
    await api.profileMove(p.id, target).catch(toast);
  }

  function projectMenu(e: MouseEvent, node: Node) {
    selected = `folder:${node.path}`;
    showMenu(e, [
      { label: "Fleet Dashboard", icon: "fleet", action: () => openFleet(node.path) },
      { separator: true },
      { label: "New Connection Here…", icon: "plus", action: () => (ui.sheet = { profile: null, group: node.path }) },
      { label: "New Sub-project…", icon: "folder-plus", action: () => newProject(node.path) },
      { separator: true },
      { label: "Rename…", icon: "edit", action: () => renameProject(node) },
      { label: "Move to Top Level", disabled: !node.path.includes("/"), action: () => api.folderRename(node.path, node.name).catch(toast) },
      { separator: true },
      { label: "Delete Project…", icon: "trash", danger: true, action: () => deleteProject(node) },
    ]);
  }

  /** Tunnels for this server that are running right now. */
  const liveTunnels = (p: Profile) => p.forwards.filter((f) => tunnelFor(p.id, f.id)?.status === "active").length;

  function tunnelItems(p: Profile): MenuItem[] {
    if (!p.forwards.length) return [];
    const items: MenuItem[] = [{ separator: true }];
    for (const f of p.forwards) {
      const t = tunnelFor(p.id, f.id);
      const label = `${f.label ? f.label + " " : ""}localhost:${f.localPort} → ${f.remoteHost}:${f.remotePort}`;
      items.push(
        t
          ? { label: `Stop ${label}`, icon: t.status === "error" ? "warning" : "check", action: () => api.tunnelStop(p.id, f.id) }
          : { label: `Start ${label}`, icon: "tunnel", action: () => api.tunnelStart(p.id, f.id).catch(toast) },
      );
    }
    return items;
  }

  function profileMenu(e: MouseEvent, p: Profile) {
    selected = p.id;
    showMenu(e, [
      { label: "Open Terminal", icon: "terminal", action: () => openTerminal(p) },
      { label: "Browse Files", icon: "folder", action: () => openFiles(p) },
      { label: "Services (systemd)", icon: "services", action: () => openServices(p) },
      ...tunnelItems(p),
      { separator: true },
      { label: "Server Dashboard", icon: "gauge", action: () => openServer(p) },
      { label: "Docker", icon: "box", action: () => openServer(p, "docker") },
      {
        label: p.watch ? "Stop Watching for Problems" : "Watch for Problems",
        icon: p.watch ? "check" : "bell",
        action: () => api.profileSetWatch(p.id, !p.watch).catch(toast),
      },
      { separator: true },
      { label: "Edit…", icon: "edit", action: () => (ui.sheet = { profile: p }) },
      { label: "Move to Project…", icon: "folder", action: () => moveProfileDialog(p) },
      { label: "Duplicate", icon: "copy", action: () => api.profileDuplicate(p.id).catch(toast) },
      { separator: true },
      { label: "Delete…", icon: "trash", danger: true, action: () => deleteProfile(p) },
    ]);
  }

  function listMenu(e: MouseEvent) {
    if ((e.target as HTMLElement).closest(".row")) return;
    showMenu(e, [
      { label: "New Connection…", icon: "plus", action: () => (ui.sheet = { profile: null }) },
      { label: "New Project…", icon: "folder-plus", action: () => newProject("") },
      { label: "Import from WinSCP / PuTTY…", icon: "import", action: () => (ui.importOpen = true) },
    ]);
  }

  function onRowKey(e: KeyboardEvent, p: Profile) {
    if (e.key === "Enter") openTerminal(p);
    else if (e.key === "Delete") deleteProfile(p);
    else onArrowKey(e);
  }

  function onArrowKey(e: KeyboardEvent) {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const rows = [...document.querySelectorAll<HTMLElement>(".sidebar .row")];
    rows[rows.indexOf(e.currentTarget as HTMLElement) + (e.key === "ArrowDown" ? 1 : -1)]?.focus();
    e.preventDefault();
  }

  // ---- dragging connections and projects into projects ------------------------
  // Pointer events rather than HTML drag-and-drop, which the webview has turned
  // off so that files can be dropped in from the desktop.

  type Dragged = { kind: "profile"; profile: Profile } | { kind: "folder"; node: Node };
  let drag = $state<null | { item: Dragged; label: string; x: number; y: number; over: string | null }>(null);
  let justDragged = false;

  function allowed(item: Dragged, target: string): boolean {
    if (item.kind === "profile") return item.profile.group !== target;
    const { path } = item.node;
    return target !== parentOf(path) && target !== path && !target.startsWith(path + "/");
  }

  function startDrag(e: PointerEvent, item: Dragged) {
    if (e.button !== 0 || searching || (e.target as HTMLElement).closest("button")) return;
    const startX = e.clientX;
    const startY = e.clientY;
    const label = item.kind === "profile" ? profileLabel(item.profile) : item.node.name;

    const move = (ev: PointerEvent) => {
      if (!drag) {
        if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 6) return;
        drag = { item, label, x: ev.clientX, y: ev.clientY, over: null };
      }
      drag.x = ev.clientX;
      drag.y = ev.clientY;
      const target = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>("[data-project]");
      const path = target?.dataset.project ?? null;
      drag.over = path !== null && allowed(item, path) ? path : null;
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      const done = drag;
      drag = null;
      if (!done) return;
      // The click that ends a drag shouldn't also open or collapse something.
      justDragged = true;
      setTimeout(() => (justDragged = false), 0);
      if (done.over === null) return;
      const target = done.over;
      const work =
        item.kind === "profile"
          ? api.profileMove(item.profile.id, target)
          : api.folderRename(item.node.path, join(target, item.node.name));
      work.then(() => target && expand(target)).catch(toast);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }

</script>

{#snippet profileRow(p: Profile, depth: number)}
  <div
    class="row"
    class:selected={selected === p.id}
    role="button"
    tabindex="0"
    style:padding-left="{8 + depth * 16}px"
    onclick={() => (selected = p.id)}
    ondblclick={() => openTerminal(p)}
    oncontextmenu={(e) => profileMenu(e, p)}
    onkeydown={(e) => onRowKey(e, p)}
    onpointerdown={(e) => startDrag(e, { kind: "profile", profile: p })}
  >
    <span class="badge"><Icon name="server" size={14} /></span>
    <span class="text">
      <span class="name">{profileLabel(p)}</span>
      <span class="sub">{p.username}@{p.host}{p.port !== 22 ? `:${p.port}` : ""}</span>
    </span>
    {#if liveTunnels(p)}
      <span class="tunnel" title="{liveTunnels(p)} tunnel{liveTunnels(p) > 1 ? 's' : ''} running"><Icon name="tunnel" size={12} /></span>
    {/if}
    {#if openCount[p.id]}
      <span class="live" title="{openCount[p.id]} open"></span>
    {/if}
    <span class="actions">
      <button class="mini" title="Open terminal" aria-label="Open terminal" onclick={(e) => { e.stopPropagation(); openTerminal(p); }}>
        <Icon name="terminal" size={14} />
      </button>
      <button class="mini" title="Browse files" aria-label="Browse files" onclick={(e) => { e.stopPropagation(); openFiles(p); }}>
        <Icon name="folder" size={14} />
      </button>
    </span>
  </div>
{/snippet}

{#snippet branch(node: Node, depth: number)}
  {#each node.folders as folder (folder.path)}
    <div
      class="row project"
      class:selected={selected === `folder:${folder.path}`}
      class:target={drag?.over === folder.path}
      role="button"
      tabindex="0"
      aria-expanded={isOpen(folder.path)}
      data-project={folder.path}
      style:padding-left="{4 + depth * 16}px"
      onclick={() => { if (!justDragged) { selected = `folder:${folder.path}`; toggle(folder.path); } }}
      oncontextmenu={(e) => projectMenu(e, folder)}
      onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { toggle(folder.path); e.preventDefault(); } else onArrowKey(e); }}
      onpointerdown={(e) => startDrag(e, { kind: "folder", node: folder })}
    >
      <span class="chevron" class:open={isOpen(folder.path)}><Icon name="chevron-right" size={10} /></span>
      <span class="folder-icon"><Icon name="folder" size={15} /></span>
      <span class="text"><span class="name">{folder.name}</span></span>
      <span class="count">{folder.count}</span>
      <span class="actions">
        <button class="mini" title="New connection in this project" aria-label="New connection in this project"
          onclick={(e) => { e.stopPropagation(); ui.sheet = { profile: null, group: folder.path }; }}>
          <Icon name="plus" size={13} />
        </button>
      </span>
    </div>
    {#if isOpen(folder.path)}
      <div class="children" data-project={folder.path} transition:slide={{ duration: 180 }}>
        {@render branch(folder, depth + 1)}
        {#if folder.count === 0 && folder.folders.length === 0}
          <p class="hollow" style:padding-left="{30 + depth * 16}px">Empty — drag a connection here</p>
        {/if}
      </div>
    {/if}
  {/each}
  {#each node.profiles as p (p.id)}
    {@render profileRow(p, depth)}
  {/each}
{/snippet}

<div class="inner">
  <div class="top" data-tauri-drag-region>
    <img src="/logo.svg" alt="" width="20" height="20" draggable="false" />
    <span>Terrust</span>
  </div>

  <div class="search">
    <Icon name="search" size={13} />
    <input placeholder="Search" bind:value={query} spellcheck="false" />
  </div>

  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <nav class="list" class:target={drag?.over === ""} data-project="" oncontextmenu={listMenu}>
    <div class="heading">This Computer</div>
    <div class="row" role="button" tabindex="0" ondblclick={() => openTerminal(null)} onclick={() => (selected = "local")}
      class:selected={selected === "local"} onkeydown={(e) => e.key === "Enter" && openTerminal(null)}>
      <span class="badge local"><Icon name="terminal" size={14} /></span>
      <span class="text"><span class="name">Local Terminal</span></span>
      <span class="actions">
        <button class="mini" title="Open terminal" aria-label="Open local terminal" onclick={() => openTerminal(null)}>
          <Icon name="terminal" size={14} />
        </button>
      </span>
    </div>

    <div class="heading with-action">
      <span>Connections</span>
      <span class="heading-actions">
        <button class="mini" title="Import from WinSCP, PuTTY or ~/.ssh/config" aria-label="Import connections" onclick={() => (ui.importOpen = true)}>
          <Icon name="import" size={14} />
        </button>
        <button class="mini" title="New project" aria-label="New project" onclick={() => newProject("")}>
          <Icon name="folder-plus" size={14} />
        </button>
      </span>
    </div>
    {@render branch(tree, 0)}

    {#if ui.profiles.length === 0 && tree.folders.length === 0}
      <p class="empty">No saved servers yet. Add one, or <button class="link" onclick={() => (ui.importOpen = true)}>import from WinSCP or PuTTY</button>.</p>
    {:else if searching && tree.count === 0}
      <p class="empty">No servers match “{query}”.</p>
    {/if}
  </nav>

  {#if drag}
    <div class="ghost" style:left="{drag.x + 12}px" style:top="{drag.y + 10}px">
      <Icon name={drag.item.kind === "profile" ? "server" : "folder"} size={13} /><span>{drag.label}</span>
    </div>
  {/if}

  <footer>
    <button class="add" onclick={() => (ui.sheet = { profile: null })}>
      <Icon name="plus" size={14} /><span>New Connection</span>
    </button>
    <button class="icon-btn" title="SSH keys" aria-label="SSH keys" onclick={() => (ui.keysOpen = true)}>
      <Icon name="key" size={15} />
    </button>
    <button class="icon-btn" title="Snippets" aria-label="Snippets" onclick={() => (ui.snippetsOpen = true)}>
      <Icon name="snippet" size={15} />
    </button>
    <button class="icon-btn" title="Settings (Ctrl+,)" aria-label="Settings" onclick={() => (ui.settingsOpen = true)}>
      <Icon name="gear" size={15} />
    </button>

  </footer>
</div>

<style>
  .inner {
    width: var(--sidebar-width);
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .top {
    height: var(--titlebar-height);
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 16px;
    font-weight: 650;
    letter-spacing: -0.01em;
  }
  .top > * {
    pointer-events: none;
  }

  .search {
    margin: 0 12px 8px;
    height: 28px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    border-radius: 7px;
    background: var(--control);
    color: var(--text-3);
    transition: box-shadow 0.15s;
  }
  .search:focus-within {
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 45%, transparent);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: none;
    color: var(--text);
    user-select: text;
  }
  .search input::placeholder {
    color: var(--text-3);
  }

  .list {
    flex: 1;
    overflow-y: auto;
    padding: 0 10px 10px;
  }
  .heading {
    padding: 12px 8px 5px;
    font-size: 11px;
    font-weight: 600;
    color: var(--text-3);
  }

  .row {
    position: relative;
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 40px;
    padding: 5px 8px;
    border-radius: 8px;
    transition: background 0.1s;
  }
  .row:hover {
    background: var(--control);
  }
  .row.selected {
    background: var(--control-active);
  }
  .row:focus-visible {
    outline-offset: -2px;
  }

  .badge {
    width: 26px;
    height: 26px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 7px;
    color: #fff;
    background: linear-gradient(180deg, #5e9eff, #0a6cf0);
    box-shadow: inset 0 0.5px 0 rgba(255, 255, 255, 0.35);
  }
  .badge.local {
    background: linear-gradient(180deg, #4a4c52, #2a2b2f);
  }

  .text {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .name,
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name {
    font-weight: 500;
  }
  .sub {
    font-size: 11px;
    color: var(--text-2);
  }

  .live {
    width: 7px;
    height: 7px;
    flex: none;
    border-radius: 50%;
    background: var(--green);
    box-shadow: 0 0 6px color-mix(in srgb, var(--green) 70%, transparent);
  }

  .actions {
    display: flex;
    gap: 2px;
    opacity: 0;
    width: 0;
    overflow: hidden;
    transition: opacity 0.12s;
  }
  .row:hover .actions,
  .row:focus-within .actions {
    opacity: 1;
    width: auto;
  }
  .row:hover .live {
    display: none;
  }
  .mini {
    width: 24px;
    height: 24px;
    display: grid;
    place-items: center;
    border-radius: 6px;
    color: var(--text-2);
    transition: background 0.1s, color 0.1s;
  }
  .mini:hover {
    background: var(--control-active);
    color: var(--text);
  }

  .empty {
    margin: 10px 8px;
    color: var(--text-3);
    font-size: 12px;
    line-height: 1.45;
  }

  footer {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 10px 10px;
    box-shadow: inset 0 0.5px 0 var(--separator);
  }
  .add {
    flex: 1;
    height: 28px;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 0 8px;
    border-radius: 7px;
    color: var(--text-2);
    font-weight: 500;
    transition: background 0.12s, color 0.12s;
  }
  .add span {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .add:hover {
    background: var(--control-hover);
    color: var(--text);
  }

  .tunnel {
    flex: none;
    color: var(--green);
    display: grid;
  }
  .row:hover .tunnel {
    display: none;
  }
  .heading-actions {
    display: flex;
    gap: 2px;
  }
  .link {
    color: var(--accent);
    font-size: inherit;
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
  }
  footer .icon-btn {
    width: 26px;
    height: 26px;
  }
  /* ---- projects ---- */
  .heading.with-action {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-bottom: 1px;
    padding-right: 4px;
  }
  .heading .mini {
    width: 22px;
    height: 22px;
    color: var(--text-3);
  }
  .row.project {
    min-height: 30px;
    gap: 5px;
  }
  .chevron {
    width: 14px;
    height: 14px;
    flex: none;
    display: grid;
    place-items: center;
    color: var(--text-3);
    transition: transform 0.22s var(--ease);
  }
  .chevron.open {
    transform: rotate(90deg);
  }
  .folder-icon {
    flex: none;
    margin-right: 3px;
    color: #4aa8ff;
  }
  .folder-icon :global(path) {
    fill: color-mix(in srgb, currentColor 28%, transparent);
  }
  .count {
    flex: none;
    min-width: 18px;
    padding: 0 5px;
    font-size: 11px;
    text-align: center;
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
  .row.project:hover .count {
    display: none;
  }
  .children {
    overflow: hidden;
  }
  .hollow {
    margin: 2px 0 6px;
    font-size: 11px;
    color: var(--text-3);
  }
  /* Where a dragged item will land. */
  .row.project.target {
    background: var(--accent);
    color: #fff;
  }
  .row.project.target .chevron,
  .row.project.target .folder-icon,
  .row.project.target .count {
    color: #fff;
  }
  .list.target {
    box-shadow: inset 0 0 0 2px var(--accent);
    border-radius: 10px;
  }
  .ghost {
    position: fixed;
    z-index: 200;
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 220px;
    padding: 5px 10px;
    border-radius: 8px;
    background: var(--accent);
    color: #fff;
    font-weight: 500;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
    pointer-events: none;
  }
  .ghost span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
