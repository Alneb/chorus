<script lang="ts">
  // A guest's Home, and their Search before they type: what they played last and their playlists, or how it works to
  // somebody who has nothing of their own yet. Nothing here is of the library (docs/design/GUESTS.md).
  import { playLoose } from "../loose";
  import { changes } from "../changes.svelte";
  import { api } from "../api/client";
  import { heardLately, must, playlists } from "../data";
  import { guestAlbums } from "../guestAlbums";
  import Load from "./Load.svelte";
  import PlaylistCard from "./PlaylistCard.svelte";
  import SongTable from "./SongTable.svelte";

  const SONGS = 8;
  const load = async () => {
    const [songs, lists, albums, loved] = await Promise.all([
      heardLately(SONGS), playlists(), guestAlbums(), api.GET("/api/likes", { params: { query: { limit: 1, brief: true } } }),
    ]);
    return { songs, lists: lists.playlists.slice(0, 12), fresh: songs.length + lists.playlists.length + albums.length + must(loved).length === 0 };
  };
</script>

<Load on={changes.history + changes.playlists + changes.library} {load}>
  {#snippet children({ songs, lists, fresh })}
    {#if songs.length > 0}
      <h2>Played lately</h2>
      <SongTable tracks={songs} play={(i) => { playLoose(songs.map((t) => t.id), i); }} />
    {/if}
    {#if lists.length > 0}
      <h2>Your playlists</h2>
      <div class="lists">{#each lists as p (p.id)}<PlaylistCard playlist={p} size={138} />{/each}</div>
    {/if}
    {#if fresh}
      <ul class="how">
        <li><b>Find</b> any song, album or artist by typing its name in Search. It plays from YouTube Music and other streaming services.</li>
        <li><b>Love</b> a song with its heart, and it is under Loved songs. The heart of an album saves it under Albums.</li>
        <li><b>Collect</b> songs in playlists: “Add to a playlist” is in the menu of every song and album.</li>
      </ul>
    {:else}
      <p>Search finds more on the streaming services.</p>
    {/if}
  {/snippet}
</Load>

<style>
  h2 {
    padding: 14px 28px 8px;
  }
  .lists {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 138px;
    gap: 18px;
    overflow-x: auto;
    padding: 2px 28px 10px;
    scrollbar-width: none;
  }
  p,
  .how {
    margin: 0;
    padding: 8px 28px;
    color: var(--ink-soft);
  }
  .how {
    display: grid;
    gap: 12px;
    max-width: 640px;
    list-style: none;
  }
  .how b {
    color: var(--ink);
  }
  @media (max-width: 720px) {
    h2,
    p,
    .how,
    .lists {
      padding-inline: 18px;
    }
  }
</style>
