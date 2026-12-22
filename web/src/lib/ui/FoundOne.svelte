<script lang="ts">
  // One album or artist that isn't in the library: a click opens it in full.
  import type { Snippet } from "svelte";
  import { remember, type FoundCard } from "../found";
  import { href } from "../router.svelte";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  const { card, round = false, corner }: { card: FoundCard; round?: boolean; corner?: Snippet | undefined } = $props();
</script>

<div class="card">
  <a href={href(card.to)} onclick={() => { remember(card); }}><Cover url={card.cover} name={card.title} size={180} {round} /><b class="cut">{card.title}<Latin text={card.title} /></b></a>
  <small class="cut" title={card.note}>{card.note}</small>
  {@render corner?.()}
</div>

<style>
  b {
    margin-top: 9px;
  }
  .card {
    position: relative;
    min-width: 0;
  }
</style>
