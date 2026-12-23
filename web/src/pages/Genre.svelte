<script lang="ts">
  // A genre, or what a composer wrote.
  import { api, type Schemas } from "../lib/api/client";
  import { composers, everything, genres, must, type Track } from "../lib/data";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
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

  async function mix(genre: Schemas["GenreUid"]): Promise<void> {
    player.play({ kind: "mix" }, await everything(genre));
  }

  const named = async (): Promise<{ name: string; songs: number; albums: number }> => {
    const g = of.page === "genre" ? (await genres()).find((x) => x.id === of.id) : (await composers()).find((x) => x.id === of.id);
    if (g === undefined) throw new Error(`no such ${of.page}`);
    return g;
  };
  const albums = async (id: Schemas["GenreUid"]): Promise<Schemas["AlbumDto"][]> => must(await api.GET("/api/genres/{id}/albums", { params: { path: { id }, query: { limit: 60 } } })).items;
</script>

<Load load={named}>
  {#snippet children(g)}
    <PageHead title={g.name.charAt(0).toUpperCase() + g.name.slice(1)}>
      <p class="soft">{count(g.songs, "song")} · {count(g.albums, "album")}</p>
      {#snippet acts()}<button type="button" class="go" onclick={() => { notices.attempt(of.page === "genre" ? mix(of.id) : play()); }}><Icon name={of.page === "genre" ? "shuffle" : "play"} />{of.page === "genre" ? "Play a mix" : "Play"}</button>{/snippet}
    </PageHead>
  {/snippet}
</Load>
{#if of.page === "genre"}
  {@const { id } = of}
  <Load load={() => albums(id)}>{#snippet children(all)}<Shelf title="Albums" albums={all} />{/snippet}</Load>
{/if}
<Load load={more}>
  <SongTable {tracks} more={() => { notices.attempt(more()); }} play={(i) => { player.play({ kind: "library" }, tracks.map((t) => t.id), i); }} />
</Load>

<style>
  .soft {
    color: var(--ink-soft);
  }
</style>
