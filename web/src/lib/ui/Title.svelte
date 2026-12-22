<script lang="ts">
  // A song's title: what is said of this recording ("live", "2011 Remaster") in a softer voice (title.ts),
  // and its Latin reading.
  import { titleParts } from "../title";
  import Latin from "./Latin.svelte";
  const { text }: { text: string } = $props();
  const parts = $derived(titleParts(text));
</script>

{parts.song}{#if parts.said !== ""}<span>{parts.said}</span>{/if}<Latin {text} />

<style>
  span {
    color: var(--ink-soft);
    font-weight: 450;
  }
</style>
