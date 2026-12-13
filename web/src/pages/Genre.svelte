<script lang="ts">
  import { api, type Schemas } from "../lib/api/client";
  import { genres, learn, must, type Track } from "../lib/data";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  const { id }: { id: Schemas["GenreUid"] } = $props();

  const SIZE = 200;
  let tracks: Track[] = $state.raw([]);
  let done = false;
  let loading = false;
  const path = $derived({ id });

  async function more(): Promise<void> {
    if (loading || done) return;
    loading = true;
    try {
      const { items } = must(await api.GET("/api/genres/{id}/tracks", { params: { path, query: { limit: SIZE, offset: tracks.length } } }));
      tracks = [...tracks, ...items];
      done = items.length < SIZE;
    } finally {
      loading = false;
    }
  }

  async function mix(): Promise<void> {
    const { items } = must(await api.GET("/api/library/random-tracks", { params: { query: { size: 200, genre: id } } }));
    learn(items);
    player.play({ kind: "mix" }, items.map((t) => t.id));
  }

  const named = async (): Promise<Schemas["GenreDto"]> => {
    const g = (await genres()).find((x) => x.id === id);
    if (g === undefined) throw new Error("no such genre");
    return g;
  };
  const albums = async (): Promise<Schemas["AlbumDto"][]> => must(await api.GET("/api/genres/{id}/albums", { params: { path, query: { limit: 60 } } })).items;
</script>

<Load load={named}>
  {#snippet children(g)}
    <PageHead title={g.name.charAt(0).toUpperCase() + g.name.slice(1)}>
      <p class="soft">{count(g.songs, "song")} · {count(g.albums, "album")}</p>
      {#snippet acts()}<button type="button" class="go" onclick={() => { notices.attempt(mix()); }}><Icon name="shuffle" />Play a mix</button>{/snippet}
    </PageHead>
  {/snippet}
</Load>
<Load load={albums}>{#snippet children(all)}<Shelf title="Albums" albums={all} />{/snippet}</Load>
<Load load={more}>
  <SongTable {tracks} more={() => { notices.attempt(more()); }} play={(i) => { player.play({ kind: "library" }, tracks.map((t) => t.id), i); }} />
</Load>

<style>
  .soft {
    color: var(--ink-soft);
  }
</style>
