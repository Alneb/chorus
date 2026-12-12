<script lang="ts">
  // Shelves first, search as one part of it. The weekly playlists and releases join them with G-314.
  import { albumShelf } from "../lib/data";
  import Load from "../lib/ui/Load.svelte";
  import SearchBox from "../lib/ui/SearchBox.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import Streams from "../lib/ui/Streams.svelte";
  import { words } from "../lib/ui/words.svelte";
</script>

<SearchBox title="Discover" hint="Find songs you don't have" />
{#if words.settled !== ""}
  {#key words.settled}<Streams q={words.settled} />{/key}
{/if}
<Load load={() => albumShelf("random")}>
  {#snippet children(albums)}<Shelf title="You have these too" note="picked at random from your library" {albums} />{/snippet}
</Load>
