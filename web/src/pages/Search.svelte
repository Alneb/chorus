<script lang="ts">
  import { playLoose } from "../lib/loose";
  import { playlists, search } from "../lib/data";
  import { offline } from "../lib/offline.svelte";
  import { prefs } from "../lib/prefs.svelte";
  import { arrangedFor, namedLists } from "../lib/search";
  import { standing } from "../lib/standing.svelte";
  import ArtistCard from "../lib/ui/ArtistCard.svelte";
  import FoundOne from "../lib/ui/FoundOne.svelte";
  import GuestFinds from "../lib/ui/GuestFinds.svelte";
  import GuestStart from "../lib/ui/GuestStart.svelte";
  import OwnedOnly from "../lib/ui/OwnedOnly.svelte";
  import Load from "../lib/ui/Load.svelte";
  import LyricsFound from "../lib/ui/LyricsFound.svelte";
  import PlaylistCard from "../lib/ui/PlaylistCard.svelte";
  import { isLink } from "../lib/searched";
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
  /** Songs beside the top result; the rest follow further down. */
  const FIRST = 4;
  /** A link leads out of the library, whatever is set. */
  const owned = (q: string): boolean => prefs.ownedOnly && !isLink(q);
  /** What the services found for these words, unless only the library counts. */
  const more = (q: string): Shared => (owned(q) || elsewhere?.q !== q ? { albums: [], artists: [], songs: 0 } : elsewhere.found);
</script>

<SearchBox title="Search" hint="Songs, albums, artists, or a link" />
{#if !standing.guest && words.settled !== "" && !isLink(words.settled)}<p class="which"><OwnedOnly /></p>{/if}

{#if words.settled === ""}<SearchedLately />{/if}
{#if words.settled === "" && !standing.guest && !offline.away}
  <Suggestions />
{:else if words.settled === ""}
  {#if standing.guest}<GuestStart />{:else}<p class="none">Type to search your library.</p>{/if}
{:else if standing.guest}
  {#key words.settled}<div {@attach searched.from(words.settled)}><GuestFinds q={words.settled} /><Streams q={words.settled} /></div>{/key}
{:else}
  {#key words.settled}
    {@const q = words.settled}
    <div {@attach searched.from(q)}>
    <Load load={() => found(q)}>
      {#snippet children(r)}
        {@const here = arrangedFor(q, r)}
        {@const lists = namedLists(q, r.playlists)}
        {@const tracks = sorts.arrange("search", here.tracks, songKeys)}
        {@const play = (list: typeof tracks, i: number): void => { playLoose(list.map((t) => t.id), i, { kind: "search", query: q }); }}
        {#if r.guessed === true}<p class="close">Nothing in your library is written “{q}”. This comes close.</p>{/if}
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
              {#each more(q).artists.slice(0, 8) as a, i (i)}<div class="else"><FoundOne card={a} round /></div>{/each}
            </div>
          </section>
        {/if}
        <Shelf title="Albums" albums={here.albums} more={more(q).albums} />
        {#if lists.length > 0}
          <section>
            <h2>Playlists</h2>
            <div class="artists">
              {#each lists.slice(0, 12) as p (p.id)}<PlaylistCard playlist={p} size={138} />{/each}
            </div>
          </section>
        {/if}
        {@const sung = r.lyrics ?? []}
        {#if sung.length > 0}
          <section>
            <h2>In the lyrics</h2>
            <LyricsFound hits={sung} play={(i) => { play(sung.map((h) => h.track), i); }} />
          </section>
        {/if}
        {@const far = more(q).songs}
        <!-- One list: the library's songs, then what only streams. The library's few aren't told twice. -->
        {@const many = tracks.length > FIRST}
        {#if many || far > 0}
          <h2 class="songs">{many ? "All songs" : tracks.length > 0 ? "More songs" : "Songs"} <SortBy view="search" /></h2>
          {#if many}<SongTable {tracks} goesOn={far > 0} play={(i) => { play(tracks, i); }} />{/if}
        {/if}
        {#if !owned(q) && !offline.away}
          <Streams {q} mine={r.tracks} artists={r.artists.map((a) => a.name)} choice={sorts.of("search")} share={(found) => { elsewhere = { q, found }; }} />
        {:else if r.tracks.length + r.albums.length + r.artists.length + lists.length + sung.length === 0}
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
  .else {
    min-width: 0;
    text-align: center;
  }
  .close {
    padding: 4px 28px 0;
    color: var(--ink-soft);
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
    .songs,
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
