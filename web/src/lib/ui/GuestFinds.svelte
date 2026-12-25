<script lang="ts">
  // What of a guest's own library has these words, before what the services find.
  import { api } from "../api/client";
  import { changes } from "../changes.svelte";
  import { must } from "../data";
  import { albumCard, guestAlbums } from "../guestAlbums";
  import { playLoose } from "../loose";
  import { hasWords, says } from "../search";
  import { trackOf } from "../song";
  import FoundCards from "./FoundCards.svelte";
  import Load from "./Load.svelte";
  import SongTable from "./SongTable.svelte";
  const { q }: { q: string } = $props();

  async function load() {
    const [albums, likes] = await Promise.all([guestAlbums(), api.GET("/api/likes", { params: { query: { limit: 10_000 } } }).then(must)]);
    return {
      albums: albums.filter((a) => says(q, `${a.title} ${a.artists.join(" ")}`)).map(albumCard),
      songs: likes.filter((l) => l.feeling === "love").flatMap((l) => trackOf(l.song) ?? []).filter((t) => hasWords(q, t)).slice(0, 5),
    };
  }
</script>

<Load extra on={changes.library} {load}>
  {#snippet children({ albums, songs })}
    <FoundCards title="Your albums" cards={albums} row />
    {#if songs.length > 0}
      <h2>Songs you love</h2>
      <SongTable tracks={songs} play={(i) => { playLoose(songs.map((t) => t.id), i); }} />
    {/if}
  {/snippet}
</Load>

<style>
  h2 {
    padding: 14px 28px 8px;
  }
  @media (max-width: 720px) {
    h2 {
      padding-inline: 18px;
    }
  }
</style>
