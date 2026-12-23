<script lang="ts">
  // "Download to this device": the app only (an album, artist or playlist downloaded in full).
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
    aria-label={kept ? `Remove ${title} from this device` : `Download ${title} to this device`}
    title={kept ? "Kept on this device; press to remove" : "Download to this device"}
    onclick={() => {
      notices.say(kept ? "Removed from this device" : "Downloading to this device");
      notices.attempt(offline.keep(kind, id, !kept));
    }}><Icon name={kept ? "kept" : "keep"} /></button>
{/if}

<style>
  .on {
    color: var(--accent);
  }
</style>
