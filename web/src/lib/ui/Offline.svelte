<script lang="ts">
  // Said while the server can't be reached: what is on screen is from this device.
  import { inApp } from "../app";
  import { live } from "../live.svelte";
  import { offline } from "../offline.svelte";
  import { unreached } from "../trouble";
  /** A connection that breaks and is back in a moment isn't worth a word. The app's core has made sure before. */
  const PATIENCE = inApp ? 0 : 4000;
  let said = $state(false);
  $effect(() => {
    if (live.connected) return;
    const t = setTimeout(() => { said = true; offline.away = offline.available; }, PATIENCE);
    return () => { clearTimeout(t); said = false; offline.away = false; };
  });
</script>

<div role="status">
  {#if said}<p>{inApp ? `Offline: ${live.trouble ?? "no connection"}. Hearts, ratings and changes to playlists are sent later.` : `${unreached()} Trying again…`}</p>{/if}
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
