<script lang="ts">
  // A genre, or what a composer wrote.
  import { api, type Schemas } from "../lib/api/client";
  import { artist, composers, everythingOf, genres, messageOf, must, Refused, type Track } from "../lib/data";
  import { curation } from "../lib/curation.svelte";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { begun } from "../lib/player/latest";
  import { Rows } from "../lib/rows";
  import { href } from "../lib/router.svelte";
  import { playRadioAround } from "../lib/ui/actions";
  import Cover from "../lib/ui/Cover.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import ListEnd from "../lib/ui/ListEnd.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  const { of }: { of: { page: "genre"; id: Schemas["GenreUid"] } | { page: "composer"; id: Schemas["ArtistUid"] } } = $props();

  const SIZE = 200;
  let tracks: readonly Track[] = $state.raw([]);
  let done = $state(false);
  /** Why the next rows couldn't be read. */
  let trouble: string | undefined = $state();
  const rows = new Rows<Track>({
    size: SIZE,
    read: async (offset) => {
      const query = { limit: SIZE, offset };
      return of.page === "genre"
        ? must(await api.GET("/api/genres/{id}/tracks", { params: { path: { id: of.id }, query } })).items
        : must(await api.GET("/api/composers/{id}/tracks", { params: { path: { id: of.id }, query } })).items;
    },
    show: (items, all) => { [tracks, done] = [items, all]; },
  });
  const ids = (some: readonly Track[]): Track["id"][] => some.map((t) => t.id);

  async function read(): Promise<void> {
    trouble = undefined;
    await rows.more().catch((e: unknown) => { trouble = messageOf(e); });
  }
  void read();

  /** Reading a genre whole takes a while. */
  async function started<T>(read: Promise<T>, play: (got: T) => void): Promise<void> {
    const still = begun();
    const got = await read;
    if (still()) play(got);
  }
  async function play(): Promise<void> {
    await started(rows.all(), (all) => { player.play({ kind: "library" }, ids(all), player.shuffled ? undefined : 0); });
  }
  async function shuffle(): Promise<void> {
    await started(rows.all(), (all) => { player.shuffle({ kind: "library" }, ids(all)); });
  }
  async function playFrom(i: number): Promise<void> {
    await started(rows.from(i), (some) => { player.play({ kind: "library" }, ids(some), i); });
  }

  async function shuffleAll(genre: Schemas["GenreUid"]): Promise<void> {
    await started(everythingOf(genre), (all) => { player.play({ kind: "library" }, all); });
  }

  /** `sings`: they have a page as an artist too. */
  interface Head { name: string; songs: number; albums: number; picture_url?: string | null; sings: boolean }
  /** The head says that it is gone; below it there is nothing more to say. */
  let lost = $state(false);
  const named = async (): Promise<Head> => {
    const g = of.page === "genre" ? (await genres()).find((x) => x.id === of.id) : (await composers()).find((x) => x.id === of.id);
    lost = g === undefined;
    if (g === undefined) throw new Refused(`This ${of.page} is no longer in the library.`, 404, true);
    return { ...g, sings: of.page === "composer" && (await artist(of.id).then((a) => a.albums.length > 0, () => false)) };
  };
  const albums = async (id: Schemas["GenreUid"]): Promise<Schemas["AlbumDto"][]> => must(await api.GET("/api/genres/{id}/albums", { params: { path: { id }, query: { limit: 60 } } })).items;
</script>

<Load load={named}>
  {#snippet children(g)}
    {#snippet portrait()}<Cover url={g.picture_url} name={g.name} size={216} round />{/snippet}
    <PageHead picture={g.picture_url ? portrait : undefined} title={g.name.charAt(0).toUpperCase() + g.name.slice(1)}>
      <p class="soft">{count(g.songs, "song")} · {count(g.albums, "album")}</p>
      {#snippet acts()}<button type="button" class="go" onclick={() => { notices.attempt(of.page === "genre" ? shuffleAll(of.id) : play()); }}><Icon name={of.page === "genre" ? "shuffle" : "play"} fill={of.page === "composer"} />{of.page === "genre" ? "Shuffle" : "Play"}</button>{#if of.page === "genre"}<button type="button" class="quiet" onclick={() => { notices.attempt(playRadioAround(of.id)); }}><Icon name="mix" />Start radio</button>{/if}{#if of.page === "composer"}<button type="button" class="quiet" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" />Shuffle</button>{/if}{#if of.page === "composer" && g.sings}<a class="quiet" title="Go to the artist" href={href({ page: "artist", id: of.id })}><Icon name="artists" />Go to the artist</a>{/if}
        {#if of.page === "genre" && curation.allowed}<a class="quiet" href={href({ page: "edit", of: { kind: "genre", id: of.id } })}><Icon name="settings" />Correct it</a>{/if}{/snippet}
    </PageHead>
  {/snippet}
</Load>
{#if !lost}
{#if of.page === "genre"}
  {@const { id } = of}
  <Load load={() => albums(id)}>{#snippet children(all)}<Shelf title="Albums" albums={all} />{/snippet}</Load>
{/if}
<SongTable {tracks} more={() => { if (trouble === undefined) void read(); }} play={(i) => { notices.attempt(playFrom(i)); }} />
<ListEnd waiting={!done && tracks.length === 0} {trouble} again={() => { void read(); }} nothing={done && tracks.length === 0 ? "None of its songs is here any more." : undefined} />
{/if}

<style>
  .soft {
    color: var(--ink-soft);
  }
</style>
