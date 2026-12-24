<script lang="ts">
  // Where a disc of an album begins; its button plays that disc.
  import Icon from "./Icon.svelte";
  const { disc, play }: { disc: number; play?: (() => void) | undefined } = $props();
</script>

<b>Disc {disc}</b>
{#if play !== undefined}<button type="button" class="round" aria-label="Play disc {disc}" title="Play disc {disc}" onclick={play}><Icon name="play" fill size={15} /></button>{/if}
