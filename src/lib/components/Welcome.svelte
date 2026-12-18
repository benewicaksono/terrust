<script lang="ts">
  import { openTerminal, ui } from "../state.svelte";
  import Icon from "./Icon.svelte";

  const shortcuts = [
    ["New local terminal", "Ctrl Shift T"],
    ["New connection", "Ctrl Shift O"],
    ["Jump to a server", "Ctrl Shift P"],
    ["Split terminal", "Ctrl Shift D"],
    ["Find in terminal", "Ctrl Shift F"],
    ["Next tab", "Ctrl Tab"],
    ["New window", "Ctrl Shift N"],
  ];
</script>

<div class="welcome">
  <img src="/logo.svg" alt="" width="104" height="104" draggable="false" />
  <h1>Terrust</h1>
  <p>Terminals and file transfers for your servers, in one window.</p>

  <div class="actions">
    <button class="btn primary" onclick={() => (ui.sheet = { profile: null })}>
      <Icon name="plus" size={13} /> New Connection
    </button>
    <button class="btn" onclick={() => openTerminal(null)}>
      <Icon name="terminal" size={14} /> Local Terminal
    </button>
    <button class="btn" onclick={() => (ui.importOpen = true)}>
      <Icon name="import" size={14} /> Import…
    </button>
  </div>

  <dl>
    {#each shortcuts as [label, keys]}
      <dt>{label}</dt>
      <dd>{#each keys.split(" ") as key}<kbd>{key}</kbd>{/each}</dd>
    {/each}
  </dl>
</div>

<style>
  .welcome {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 24px;
    text-align: center;
    animation: rise 0.5s var(--ease);
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(10px);
    }
  }
  img {
    filter: drop-shadow(0 10px 24px rgba(0, 0, 0, 0.35));
  }
  h1 {
    margin: 14px 0 4px;
    font-size: 26px;
    font-weight: 650;
    letter-spacing: -0.02em;
  }
  p {
    margin: 0;
    color: var(--text-2);
  }
  .actions {
    display: flex;
    gap: 10px;
    margin: 22px 0 30px;
  }
  .actions .btn {
    display: flex;
    align-items: center;
    gap: 7px;
    height: 32px;
    padding: 0 16px;
    border-radius: 8px;
  }
  dl {
    display: grid;
    grid-template-columns: auto auto;
    gap: 8px 28px;
    margin: 0;
    color: var(--text-2);
    font-size: 12px;
  }
  dt {
    text-align: right;
  }
  dd {
    margin: 0;
    display: flex;
    gap: 4px;
  }
  kbd {
    font: inherit;
    font-size: 11px;
    min-width: 20px;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--control);
    box-shadow: inset 0 0 0 0.5px var(--border);
    color: var(--text-2);
  }
</style>
