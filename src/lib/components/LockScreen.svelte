<script lang="ts">
  import { api } from "../api";
  import { ui } from "../state.svelte";

  let password = $state("");
  let wrong = $state(false);
  let busy = $state(false);
  let input = $state<HTMLInputElement>();

  $effect(() => {
    input?.focus();
  });

  async function unlock(e: Event) {
    e.preventDefault();
    if (!password || busy) return;
    busy = true;
    const ok = await api.lockUnlock(password).catch(() => false);
    busy = false;
    if (ok) {
      password = "";
      ui.lock.locked = false;
    } else {
      wrong = true;
      password = "";
      setTimeout(() => (wrong = false), 500);
      input?.focus();
    }
  }
</script>

<div class="lock">
  <form class="box" class:shake={wrong} onsubmit={unlock}>
    <img src="/logo.svg" alt="" width="72" height="72" draggable="false" />
    <h1>Terrust is locked</h1>
    <p>Enter the master password to continue.</p>
    <input bind:this={input} class="field" type="password" bind:value={password} placeholder="Master password" aria-label="Master password" autocomplete="current-password" />
    <button class="btn primary" disabled={!password || busy} type="submit">{busy ? "Checking…" : "Unlock"}</button>
  </form>
</div>

<style>
  .lock {
    position: fixed;
    inset: 0;
    z-index: 1000;
    display: grid;
    place-items: center;
    background: var(--bg-window);
  }
  .box {
    width: 300px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    text-align: center;
  }
  h1 {
    margin: 6px 0 0;
    font-size: 18px;
  }
  p {
    margin: 0 0 6px;
    color: var(--text-2);
  }
  .field,
  .btn {
    width: 100%;
    height: 32px;
  }
  .shake {
    animation: shake 0.4s;
  }
  @keyframes shake {
    20%,
    60% {
      transform: translateX(-8px);
    }
    40%,
    80% {
      transform: translateX(8px);
    }
  }
</style>
