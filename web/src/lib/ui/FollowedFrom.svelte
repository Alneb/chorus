<script lang="ts">
  // Where a followed playlist comes from.
  import type { Schemas } from "../api/client";
  const { from }: { from: Schemas["Followed"] } = $props();
</script>

<p>
  {#if from.gone}
    It followed <a href={from.address} target="_blank" rel="noopener">a ListenBrainz playlist</a> that is no longer there, or no longer public. The songs stay.
  {:else}
    Follows <a href={from.address} target="_blank" rel="noopener">a ListenBrainz playlist</a>{from.by === null || from.by === undefined ? "" : ` by ${from.by}`}. To change its songs, save a copy.
  {/if}
</p>

<style>
  p {
    color: var(--ink-soft);
  }
</style>
