<script lang="ts">
  // Said while the server can't be reached: what is on screen is from this device.
  import { inApp } from "../app";
  import { live } from "../live.svelte";
  /** A connection that breaks and is back in a moment isn't worth a word. */
  const PATIENCE = 4000;
  let said = $state(false);
  $effect(() => {
    if (live.connected) return;
    const t = setTimeout(() => { said = true; }, PATIENCE);
    return () => { clearTimeout(t); said = false; };
  });
</script>

<div role="status">
  {#if said}<p>{inApp ? "Offline. The songs kept on this device still play." : "No connection to the server. Trying again…"}</p>{/if}
</div>

<style>
  p {
    margin: 0;
    padding: 8px 18px;
    background: color-mix(in oklab, var(--accent) 16%, var(--panel));
    color: var(--ink);
    font-size: var(--size-small);
    font-weight: 600;
    text-align: center;
  }
</style>
