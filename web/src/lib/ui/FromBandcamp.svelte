<script lang="ts">
  // One's own Bandcamp: what was bought there, what is on the wishlist, and what those one follows put out.
  import { bandcamp, lists } from "../bandcamp.svelte";
  import { boughtCards, wishCards } from "../bandcampCards";
  import FoundCards from "./FoundCards.svelte";
  import Load from "./Load.svelte";
  const bought = $derived(boughtCards(bandcamp.mine?.purchases ?? []));
</script>

<FoundCards title="Bought" cards={bought} />
<Load load={lists} waiting="Reading your lists at Bandcamp…">
  {#snippet children({ wishes, news })}
    {@const cards = wishCards(wishes, bandcamp.albums)}
    <FoundCards title="New from artists you follow" cards={wishCards(news, bandcamp.albums)} />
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
