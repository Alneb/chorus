<script lang="ts">
  // One's own Bandcamp: what was bought there, and what is on the wishlist.
  import { bandcamp, boughtCards, wishCards, wishlist } from "../bandcamp.svelte";
  import FoundCards from "./FoundCards.svelte";
  import Load from "./Load.svelte";
  const bought = $derived(boughtCards(bandcamp.mine?.purchases ?? []));
</script>

<FoundCards title="Bought" cards={bought} />
<Load load={wishlist} waiting="Reading your wishlist at Bandcamp…">
  {#snippet children(wishes)}
    {@const cards = wishCards(wishes, bandcamp.albums)}
    <FoundCards title="Wishlist" {cards} />
    {#if cards.length === 0}<p>{bought.length === 0 ? "Nothing bought at Bandcamp yet, and nothing on your wishlist there." : "Nothing else is on your wishlist at Bandcamp."}</p>{/if}
  {/snippet}
</Load>

<style>
  p {
    padding: 14px var(--side);
    color: var(--ink-soft);
  }
</style>
