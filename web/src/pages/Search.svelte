<script lang="ts">
  import { search } from "../lib/data";
  import { player } from "../lib/player";
  import { prefs } from "../lib/prefs.svelte";
  import { href } from "../lib/router.svelte";
  import OwnedOnly from "../lib/ui/OwnedOnly.svelte";
  import Load from "../lib/ui/Load.svelte";
  import SearchBox from "../lib/ui/SearchBox.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import Streams, { type Shared } from "../lib/ui/Streams.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { words } from "../lib/ui/words.svelte";
  import { arranged, OWN, trackKeys, type Choice } from "../lib/view";

  let choice: Choice = $state.raw(OWN);
  let elsewhere: { q: string; found: Shared } | undefined = $state.raw();
  /** What the services found for these words, unless only the library counts. */
  const more = (q: string): Shared => (prefs.ownedOnly || elsewhere?.q !== q ? { albums: [], artists: [] } : elsewhere.found);
</script>

<SearchBox title="Search" hint="Songs, albums, artists" />
<p class="which"><OwnedOnly /></p>

{#if words.settled === ""}
  <p class="none">Type to search everything: your library, and songs you don’t have yet.</p>
{:else}
  {#key words.settled}
    {@const q = words.settled}
    <Load load={() => search(q)}>
      {#snippet children(r)}
        {@const tracks = arranged(r.tracks, trackKeys, choice)}
        {#if r.artists.length + more(q).artists.length > 0}
          <section>
            <h2>Artists</h2>
            <div class="artists">
              {#each r.artists.slice(0, 8) as a (a.id)}<a class="quiet" href={href({ page: "artist", id: a.id })}>{a.name}</a>{/each}
              {#each more(q).artists.slice(0, 8) as a (a.title)}<a class="quiet else" href={href(a.to)}>{a.title}</a>{/each}
            </div>
          </section>
        {/if}
        <Shelf title="Albums" albums={r.albums} more={more(q).albums} />
        {#if r.tracks.length > 0}
          <h2 class="songs">Songs <SortBy list="search" {choice} change={(c) => { choice = c; }} /></h2>
          <SongTable {tracks} play={(i) => { player.play({ kind: "search", query: q }, tracks.map((t) => t.id), i); }} />
        {/if}
        {#if !prefs.ownedOnly}
          <Streams {q} mine={r.tracks} artists={r.artists.map((a) => a.name)} {choice} share={(found) => { elsewhere = { q, found }; }} />
        {:else if r.tracks.length + r.albums.length + r.artists.length === 0}
          <p class="none">Nothing like that in your library.</p>
        {/if}
      {/snippet}
    </Load>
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
  .which {
    padding: 0 28px 8px;
  }
  .artists .else {
    color: var(--ink-soft);
  }
  .none {
    padding: 8px 28px;
    color: var(--ink-soft);
  }
</style>
