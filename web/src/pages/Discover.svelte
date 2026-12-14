<script lang="ts">
  // What to hear next: artists near the ones the user plays, songs they left behind, and a search of
  // the stream sources.
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { albumShelf, learn, must, mustBeDone } from "../lib/data";
  import { ago } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import type { FoundCard } from "../lib/found";
  import FoundCards from "../lib/ui/FoundCards.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import ListedSongs from "../lib/ui/ListedSongs.svelte";
  import Load from "../lib/ui/Load.svelte";
  import SearchBox from "../lib/ui/SearchBox.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import Streams from "../lib/ui/Streams.svelte";
  import { words } from "../lib/ui/words.svelte";

  type Suggested = Schemas["SuggestedArtistDto"];
  let shelves: Schemas["DiscoverHome"]["shelves"] = $state.raw([]);
  let dismissed: readonly string[] = $state.raw([]);

  async function load(): Promise<void> {
    shelves = must(await api.GET("/api/discover/home")).shelves;
  }

  const card = ({ artist, because }: Suggested): FoundCard => ({
    to: artist.id === null || artist.id === undefined ? { page: "found", what: "artist", at: `musicbrainz:${artist.mbid}` } : { page: "artist", id: artist.id },
    title: artist.name,
    note: because.length === 0 ? "" : `because you play ${because.map((b) => b.name).join(", ")}`,
    cover: artist.picture_url,
  });

  const albumCard = (a: Schemas["SuggestedAlbumDto"]): FoundCard => ({
    to: { page: "found", what: "album", at: a.at },
    title: a.title,
    note: [a.artist, a.date?.slice(0, 4) ?? ""].filter((x) => x !== "").join(" · "),
    cover: a.cover_url,
  });

  async function dismiss(a: Suggested["artist"], on: boolean): Promise<void> {
    mustBeDone(await api.POST("/api/discover/dismiss", { body: { mbid: a.mbid, dismissed: on } }));
    dismissed = on ? [...dismissed, a.mbid] : dismissed.filter((m) => m !== a.mbid);
    if (on) notices.say(`${a.name} won’t be suggested again.`, { label: "Undo", act: () => dismiss(a, false) });
  }
</script>

<SearchBox title="Discover" hint="Find songs you don't have" />
{#if words.settled !== ""}
  {#key words.settled}<Streams q={words.settled} />{/key}
{/if}
<Load on={changes.history} {load}>
  {#each shelves as s (s.kind)}
    {#if s.kind === "artists_for_you"}
      {@const artists = s.artists.filter((a) => !dismissed.includes(a.artist.mbid))}
      <FoundCards title="Artists for you" cards={artists.map(card)} row round>
        {#snippet corner(i)}
          {@const a = artists[i]}
          {#if a !== undefined}
            <button type="button" class="round no" aria-label="Don’t suggest {a.artist.name}" title="Don’t suggest again" onclick={() => { notices.attempt(dismiss(a.artist, true)); }}><Icon name="close" size={15} /></button>
          {/if}
        {/snippet}
      </FoundCards>
    {:else if s.kind === "albums_for_you"}
      <FoundCards title="Albums you don’t have" note="by artists you play" cards={s.albums.map(albumCard)} row />
    {:else if s.kind === "songs_for_you"}
      <h2>Songs to try <small>you never played these</small></h2>
      <ListedSongs tracks={s.songs} cover={undefined} />
    {:else if s.kind === "rediscover" && s.songs.length > 0}
      {@const tracks = s.songs.map((x) => x.track)}
      <h2>Not heard for a while <small>last played {ago(Math.max(...s.songs.map((x) => x.last_at)))} or earlier</small></h2>
      <SongTable {tracks} play={(i) => { learn(tracks); player.play({ kind: "mix" }, tracks.map((t) => t.id), i); }} />
    {/if}
  {/each}
</Load>
<Load load={() => albumShelf("random")}>
  {#snippet children(albums)}<Shelf title="You have these too" note="picked at random from your library" {albums} />{/snippet}
</Load>

<style>
  h2 {
    padding: 14px 28px 8px;
  }
  h2 small {
    margin-inline-start: 10px;
    font-weight: 450;
  }
  .no {
    position: absolute;
    top: 4px;
    inset-inline-end: 4px;
    background: var(--panel);
    opacity: 0;
  }
  :global(.card):hover > .no,
  .no:focus-visible {
    opacity: 1;
  }
  @media (hover: none) {
    .no {
      opacity: 1;
    }
  }
</style>
