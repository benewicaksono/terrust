<script lang="ts">
  import { settleDialog, type DialogSpec } from "../state.svelte";
  import Icon from "./Icon.svelte";

  let { spec }: { spec: DialogSpec } = $props();

  // svelte-ignore state_referenced_locally
  let value = $state(spec.value ?? "");
  let input = $state<HTMLInputElement>();

  $effect(() => {
    input?.focus();
    input?.select();
  });

  function confirm() {
    if (spec.kind === "input" && !value && !spec.allowEmpty) return;
    settleDialog(spec.id, spec.kind === "input" ? value : "yes");
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") settleDialog(spec.id, null);
    // Enter on a focused button presses that button (Cancel stays Cancel).
    else if (e.key === "Enter" && (e.target as HTMLElement).tagName === "BUTTON") return;
    else if (e.key === "Enter") confirm();
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onkeydown={onKeydown}>
  <div class="alert" role="alertdialog" aria-modal="true" aria-label={spec.title}>
    <span class="icon {spec.icon}"><Icon name={spec.icon} size={26} /></span>
    <h2>{spec.title}</h2>
    {#if spec.message}<p>{spec.message}</p>{/if}
    {#if spec.detail}<pre class="mono">{spec.detail}</pre>{/if}
    {#if spec.kind === "input"}
      <input class="field" bind:this={input} bind:value type={spec.password ? "password" : "text"} placeholder={spec.placeholder} spellcheck="false"
        list={spec.options ? `options-${spec.id}` : undefined} />
      {#if spec.options}
        <datalist id="options-{spec.id}">{#each spec.options as option}<option value={option}></option>{/each}</datalist>
      {/if}
    {/if}
    <div class="buttons">
      <!-- svelte-ignore a11y_autofocus -->
      <button class="btn" autofocus={spec.kind === "confirm" && !!spec.danger} onclick={() => settleDialog(spec.id, null)}>Cancel</button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="btn {spec.danger ? 'danger' : 'primary'}" autofocus={spec.kind === "confirm" && !spec.danger} onclick={confirm}>{spec.confirm}</button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 150;
    display: grid;
    place-items: center;
    background: var(--backdrop);
    animation: fade 0.18s ease-out;
  }
  .alert {
    width: 300px;
    padding: 22px 18px 16px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    border-radius: 14px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow-pop);
    animation: pop 0.32s var(--ease-pop);
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes pop {
    from {
      opacity: 0;
      transform: scale(0.86);
    }
  }
  .icon {
    width: 52px;
    height: 52px;
    display: grid;
    place-items: center;
    border-radius: 13px;
    margin-bottom: 12px;
    color: #fff;
    background: linear-gradient(180deg, #5e9eff, #0a6cf0);
    box-shadow: inset 0 0.5px 0 rgba(255, 255, 255, 0.35), 0 4px 12px rgba(0, 0, 0, 0.25);
  }
  .icon.warning {
    background: linear-gradient(180deg, #ffc044, #f08a00);
  }
  .icon.lock {
    background: linear-gradient(180deg, #8e8e93, #5a5a5f);
  }
  h2 {
    margin: 0 0 6px;
    font-size: 13px;
    font-weight: 700;
    overflow-wrap: anywhere;
  }
  p {
    margin: 0 0 4px;
    font-size: 12px;
    line-height: 1.45;
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  pre {
    width: 100%;
    margin: 8px 0 0;
    padding: 8px;
    border-radius: 7px;
    background: var(--control);
    font-size: 10.5px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    color: var(--text);
  }
  .field {
    margin-top: 10px;
  }
  .buttons {
    width: 100%;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin-top: 16px;
  }
</style>
