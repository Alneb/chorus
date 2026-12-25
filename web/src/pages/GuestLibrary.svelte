<script lang="ts">
  // The albums a guest saved, or the artists of those and of the songs they love (docs/design/GUESTS.md).
  import { api } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must } from "../lib/data";
  import type { FoundCard } from "../lib/found";
  import { albumCard, artistsOf, guestAlbums } from "../lib/guestAlbums";
  import { trackOf } from "../lib/song";
  import FoundOne from "../lib/ui/FoundOne.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  const { what }: { what: "albums" | "artists" } = $props();

  async function load(): Promise<FoundCard[]> {
    if (what === "albums") return (await guestAlbums()).map(albumCard);
    const [albums, likes] = await Promise.all([guestAlbums(), api.GET("/api/likes", { params: { query: { limit: 10_000 } } }).then(must)]);
    const songs = likes.filter((l) => l.feeling === "love").flatMap((l) => trackOf(l.song)?.artist ?? []);
    return artistsOf(albums, songs).map((name) => ({ to: { page: "found", what: "artist", at: `name:${name}` }, title: name, note: "", cover: null }));
  }
</script>

<LibraryHead page={what} />
<Load on={changes.library} {load}>
  {#snippet children(cards)}
    {#if cards.length > 0}
      <div class="grid">{#each cards as card (card.to)}<FoundOne {card} round={what === "artists"} />{/each}</div>
    {:else}
      <p>{what === "albums" ? "Save an album with its heart and it shows up here." : "The artists of the albums you save and the songs you love show up here."}</p>
    {/if}
  {/snippet}
</Load>

<style>
  p {
    padding: 8px 28px;
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    p {
      padding-inline: 18px;
    }
  }
</style>
