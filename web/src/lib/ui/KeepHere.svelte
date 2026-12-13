<script lang="ts">
  // "Keep on this device": the app only (an album, artist or playlist downloaded in full).
  import { notices } from "../notices.svelte";
  import { offline, type PinKind } from "../offline.svelte";
  import Icon from "./Icon.svelte";
  const { kind, id, title }: { kind: PinKind; id: string; title: string } = $props();
  const kept = $derived(offline.kept(kind, id));
</script>

{#if offline.available}
  <button
    type="button"
    class="round"
    class:on={kept}
    aria-pressed={kept}
    aria-label={kept ? `Stop keeping ${title} on this device` : `Keep ${title} on this device`}
    title={kept ? "Kept on this device" : "Keep on this device"}
    onclick={() => {
      notices.attempt(offline.keep(kind, id, !kept).then(() => { notices.say(kept ? "No longer kept on this device" : "Kept on this device"); }));
    }}><Icon name="keep" /></button>
{/if}

<style>
  .on {
    color: var(--accent);
  }
</style>
