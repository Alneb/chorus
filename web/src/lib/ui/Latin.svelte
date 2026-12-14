<script lang="ts">
  // The Latin reading of a name in another script, beside the original. Nothing for a Latin name.
  import { learnRomanised, romanised } from "../romanised.svelte";
  const { text, line = false }: { text: string; line?: boolean } = $props();
  $effect(() => { learnRomanised([text]); });
  const latin = $derived(romanised(text));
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
