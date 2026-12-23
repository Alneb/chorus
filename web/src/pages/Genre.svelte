<script lang="ts">
  // A genre, or what a composer wrote.
  import { api, type Schemas } from "../lib/api/client";
  import { artist, composers, everything, genres, must, type Track } from "../lib/data";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  const { of }: { of: { page: "genre"; id: Schemas["GenreUid"] } | { page: "composer"; id: Schemas["ArtistUid"] } } = $props();

  const SIZE = 200;
  let tracks: Track[] = $state.raw([]);
  let done = false;
  let reading: Promise<void> | undefined;
  const page = async (offset: number): Promise<Track[]> => {
    const query = { limit: SIZE, offset };
    return of.page === "genre"
      ? must(await api.GET("/api/genres/{id}/tracks", { params: { path: { id: of.id }, query } })).items
      : must(await api.GET("/api/composers/{id}/tracks", { params: { path: { id: of.id }, query } })).items;
  };

  async function next(): Promise<void> {
    const items = await page(tracks.length);
    tracks = [...tracks, ...items];
    done = items.length < SIZE;
  }

  /** The next page; whoever asks while it is read waits for the same one. */
  async function more(): Promise<void> {
    if (!done) await (reading ??= next().finally(() => (reading = undefined)));
  }

  /** All of them, also those not read yet. */
  async function play(): Promise<void> {
    while (!done) await more();
    player.play({ kind: "library" }, tracks.map((t) => t.id));
  }

  async function shuffle(): Promise<void> {
    while (!done) await more();
    player.shuffle({ kind: "library" }, tracks.map((t) => t.id));
  }

  /** From this row on, also the songs that aren't read yet: a queue as long as anyone listens. */
  async function playFrom(i: number): Promise<void> {
    while (!done && tracks.length < i + 500) await more();
    player.play({ kind: "library" }, tracks.map((t) => t.id), i);
  }

  async function mix(genre: Schemas["GenreUid"]): Promise<void> {
    player.play({ kind: "mix" }, await everything(genre));
  }

  /** `sings`: they have a page as an artist too. */
  interface Head { name: string; songs: number; albums: number; picture_url?: string | null; sings: boolean }
  const named = async (): Promise<Head> => {
    const g = of.page === "genre" ? (await genres()).find((x) => x.id === of.id) : (await composers()).find((x) => x.id === of.id);
    if (g === undefined) throw new Error(`no such ${of.page}`);
    return { ...g, sings: of.page === "composer" && (await artist(of.id).then((a) => a.albums.length > 0, () => false)) };
  };
  const albums = async (id: Schemas["GenreUid"]): Promise<Schemas["AlbumDto"][]> => must(await api.GET("/api/genres/{id}/albums", { params: { path: { id }, query: { limit: 60 } } })).items;
</script>

<Load load={named}>
  {#snippet children(g)}
    {#snippet portrait()}<Cover url={g.picture_url} name={g.name} size={216} round />{/snippet}
    <PageHead picture={g.picture_url ? portrait : undefined} title={g.name.charAt(0).toUpperCase() + g.name.slice(1)}>
      <p class="soft">{count(g.songs, "song")} · {count(g.albums, "album")}</p>
      {#snippet acts()}<button type="button" class="go" onclick={() => { notices.attempt(of.page === "genre" ? mix(of.id) : play()); }}><Icon name={of.page === "genre" ? "shuffle" : "play"} fill={of.page === "composer"} />{of.page === "genre" ? "Play a mix" : "Play"}</button>{#if of.page === "composer"}<button type="button" class="quiet" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" />Shuffle</button>{/if}{#if of.page === "composer" && g.sings}<a class="quiet" title="Go to the artist" href={href({ page: "artist", id: of.id })}><Icon name="artists" />Go to the artist</a>{/if}{/snippet}
    </PageHead>
  {/snippet}
</Load>
{#if of.page === "genre"}
  {@const { id } = of}
  <Load load={() => albums(id)}>{#snippet children(all)}<Shelf title="Albums" albums={all} />{/snippet}</Load>
{/if}
<Load waiting="Loading…" load={more}>
  <SongTable {tracks} more={() => { notices.attempt(more()); }} play={(i) => { notices.attempt(playFrom(i)); }} />
</Load>

<style>
  .soft {
    color: var(--ink-soft);
  }
</style>
