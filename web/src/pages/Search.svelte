<script lang="ts">
  import { playlists, search } from "../lib/data";
  import { count } from "../lib/format";
  import { offline } from "../lib/offline.svelte";
  import { player } from "../lib/player";
  import { prefs } from "../lib/prefs.svelte";
  import { arrangedFor, namedLists } from "../lib/search";
  import { href } from "../lib/router.svelte";
  import { standing } from "../lib/standing.svelte";
  import ArtistCard from "../lib/ui/ArtistCard.svelte";
  import FoundOne from "../lib/ui/FoundOne.svelte";
  import OwnedOnly from "../lib/ui/OwnedOnly.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PlaylistPicture from "../lib/ui/PlaylistPicture.svelte";
  import { searched } from "../lib/ui/searched.svelte";
  import SearchedLately from "../lib/ui/SearchedLately.svelte";
  import SearchBox from "../lib/ui/SearchBox.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import Suggestions from "../lib/ui/Suggestions.svelte";
  import Streams, { type Shared } from "../lib/ui/Streams.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import TopResult from "../lib/ui/TopResult.svelte";
  import { words } from "../lib/ui/words.svelte";
  import { songKeys, sorts } from "../lib/ui/sorting.svelte";

  /** A search is worth showing without the playlists too. */
  const found = async (q: string) => {
    const [mine, lists] = await Promise.all([search(q), playlists().catch(() => undefined)]);
    return { ...mine, playlists: lists?.playlists ?? [] };
  };
  let elsewhere: { q: string; found: Shared } | undefined = $state.raw();
  /** What the services found for these words, unless only the library counts. */
  /** Songs beside the top result; the rest follow further down. */
  const FIRST = 4;
  const more = (q: string): Shared => (prefs.ownedOnly || elsewhere?.q !== q ? { albums: [], artists: [] } : elsewhere.found);
</script>

<SearchBox title="Search" hint="Songs, albums, artists" />
{#if !standing.guest && words.settled !== ""}<p class="which"><OwnedOnly /></p>{/if}

{#if words.settled === ""}<SearchedLately />{/if}
{#if words.settled === "" && !standing.guest && !offline.away}
  <Suggestions />
{:else if words.settled === ""}
  <p class="none">{standing.guest ? "Type to find songs, albums and artists on the streaming services." : "Type to search your library."}</p>
{:else if standing.guest}
  {#key words.settled}<div {@attach searched.from(words.settled)}><Streams q={words.settled} /></div>{/key}
{:else}
  {#key words.settled}
    {@const q = words.settled}
    <div {@attach searched.from(q)}>
    <Load load={() => found(q)}>
      {#snippet children(r)}
        {@const here = arrangedFor(q, r)}
        {@const lists = namedLists(q, r.playlists)}
        {@const tracks = sorts.arrange("search", here.tracks, songKeys)}
        {@const play = (list: typeof tracks, i: number): void => { player.play({ kind: "search", query: q }, list.map((t) => t.id), i); }}
        {#if here.top !== undefined}
          <div class="first" class:alone={here.tracks.length === 0}>
            <section><h2>Top result</h2><TopResult top={here.top} /></section>
            {#if here.tracks.length > 0}
              <section class="few"><h2>Songs</h2><SongTable tracks={here.tracks.slice(0, FIRST)} play={(i) => { play(here.tracks, i); }} /></section>
            {/if}
          </div>
        {/if}
        {#if here.artists.length + more(q).artists.length > 0}
          <section>
            <h2>Artists</h2>
            <div class="artists">
              {#each here.artists.slice(0, 8) as a (a.id)}<ArtistCard artist={a} />{/each}
              {#each more(q).artists.slice(0, 8) as a (a.title)}<div class="else"><FoundOne card={a} round /></div>{/each}
            </div>
          </section>
        {/if}
        <Shelf title="Albums" albums={here.albums} more={more(q).albums} />
        {#if lists.length > 0}
          <section>
            <h2>Playlists</h2>
            <div class="artists lists">
              {#each lists.slice(0, 12) as p (p.id)}
                <a href={href({ page: "playlist", id: p.id })}><PlaylistPicture of={p} name={p.name} size={138} /><b class="cut">{p.name}</b><small class="cut">{count(p.entries, "song")}</small></a>
              {/each}
            </div>
          </section>
        {/if}
        {#if tracks.length > FIRST}
          <h2 class="songs">All songs <SortBy view="search" /></h2>
          <SongTable {tracks} play={(i) => { play(tracks, i); }} />
        {/if}
        {#if !prefs.ownedOnly && !offline.away}
          <Streams {q} mine={r.tracks} artists={r.artists.map((a) => a.name)} choice={sorts.of("search")} share={(found) => { elsewhere = { q, found }; }} />
        {:else if r.tracks.length + r.albums.length + r.artists.length + lists.length === 0}
          <p class="none">Nothing like that in your library.</p>
        {/if}
      {/snippet}
    </Load>
    </div>
  {/key}
{/if}

<style>
  section {
    padding: 14px 0 10px;
  }
  h2 {
    padding: 0 28px;
    margin-bottom: 12px;
  }
  .first {
    display: grid;
    grid-template-columns: minmax(260px, 2fr) minmax(0, 3fr);
    align-items: stretch;
  }
  .first.alone {
    grid-template-columns: minmax(0, 460px);
  }
  .first section:first-child {
    display: grid;
    grid-template-rows: auto 1fr;
    padding-inline-start: 28px;
  }
  .first section:first-child h2 {
    padding: 0;
  }
  .songs {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 0;
    padding: 14px 28px 8px;
  }
  .artists {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 138px;
    gap: 18px;
    overflow-x: auto;
    padding: 2px 28px 10px;
    scrollbar-width: none;
  }
  .lists a {
    display: grid;
    min-width: 0;
  }
  .lists b {
    margin-top: 8px;
  }
  .lists small {
    color: var(--ink-soft);
  }
  .else {
    min-width: 0;
    text-align: center;
  }
  .which {
    padding: 0 28px 4px;
  }
  .none {
    padding: 8px 28px;
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    h2,
    .which,
    .none {
      padding-inline: 18px;
    }
    .first,
    .first.alone {
      grid-template-columns: minmax(0, 1fr);
    }
    .first section:first-child {
      padding-inline: 18px;
    }
    .few h2 {
      margin-bottom: 4px;
    }
    .artists {
      grid-auto-columns: 112px;
      gap: 14px;
      padding-inline: 18px;
    }
  }
</style>
