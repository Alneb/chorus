<script lang="ts">
  // The Latin reading of a name in another script, beside the original. Nothing for a Latin name. `own`: how the
  // song's own romanised words have it ("" when they need none); then nobody is asked.
  import { learnRomanised, romanised } from "../romanised.svelte";
  const { text, line = false, own }: { text: string; line?: boolean; own?: string | undefined } = $props();
  $effect(() => { if (own === undefined) learnRomanised([text]); });
  const latin = $derived(own === undefined ? romanised(text) : own === "" ? undefined : own);
</script>

{#if latin !== undefined}<span class:line lang="und-Latn">{` ${latin}`}</span>{/if}

<style>
  span {
    color: var(--ink-soft);
    font-size: 0.82em;
    font-weight: 450;
  }
  .line {
    display: block;
    font-size: 0.62em;
  }
</style>
