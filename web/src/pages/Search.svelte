<script lang="ts">
  import { search } from "../lib/data";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import Load from "../lib/ui/Load.svelte";
  import SearchBox from "../lib/ui/SearchBox.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import Streams from "../lib/ui/Streams.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { words } from "../lib/ui/words.svelte";
  import { arranged, OWN, trackKeys, type Choice } from "../lib/view";

  let choice: Choice = $state.raw(OWN);
</script>

<SearchBox title="Search" hint="Songs, albums, artists" />

{#if words.settled === ""}
  <p class="none">Type to search your library. Songs from your stream sources are found below them.</p>
{:else}
  {#key words.settled}
    {@const q = words.settled}
    <Load load={() => search(q)}>
      {#snippet children(r)}
        {@const tracks = arranged(r.tracks, trackKeys, choice)}
        {#if r.artists.length > 0}
          <section>
            <h2>Artists</h2>
            <div class="artists">
              {#each r.artists.slice(0, 8) as a (a.id)}<a class="quiet" href={href({ page: "artist", id: a.id })}>{a.name}</a>{/each}
            </div>
          </section>
        {/if}
        <Shelf title="Albums" albums={r.albums} />
        {#if r.tracks.length > 0}
          <h2 class="songs">Songs <SortBy list="search" {choice} change={(c) => { choice = c; }} /></h2>
          <SongTable {tracks} play={(i) => { player.play({ kind: "search", query: q }, tracks.map((t) => t.id), i); }} />
        {/if}
        {#if r.artists.length + r.albums.length + r.tracks.length === 0}
          <p class="none">Nothing in your library for “{q}”.</p>
        {/if}
      {/snippet}
    </Load>
    <Streams {q} />
  {/key}
{/if}

<style>
  section {
    padding: 8px 28px;
  }
  .songs {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 28px;
  }
  .artists {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 10px;
  }
  .artists .quiet {
    padding: 0 18px;
    min-height: 40px;
  }
  .none {
    padding: 8px 28px;
    color: var(--ink-soft);
  }
</style>
