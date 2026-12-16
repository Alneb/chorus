<script lang="ts">
  import { api } from "../lib/api/client";
  import { around, everything, must, type Order, type Track } from "../lib/data";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import Sort from "../lib/ui/Sort.svelte";

  const SIZE = 200;
  let order: Order = $state("name");
  let tracks: Track[] = $state.raw([]);
  let done = $state(false);
  let loading = false;

  async function load(): Promise<void> {
    if (loading || done) return;
    loading = true;
    const of = order;
    try {
      const { items } = must(await api.GET("/api/library/tracks", { params: { query: { order: of, limit: SIZE, offset: tracks.length } } }));
      if (of !== order) return;
      tracks = [...tracks, ...items];
      done = items.length < SIZE || of === "random";
    } finally {
      loading = false;
    }
  }
  const more = (): void => {
    notices.attempt(load());
  };

  function sortBy(o: Order): void {
    order = o;
    tracks = [];
    done = false;
    loading = false;
    more();
  }

  /** The whole list from this song on, not only the rows on the page. */
  async function play(i: number): Promise<void> {
    const song = tracks[i];
    if (song === undefined) return;
    const all = done || order === "random" ? undefined : await around(song.id, i, order);
    if (all !== undefined) player.play({ kind: "library" }, all.tracks, all.at);
    else player.play({ kind: "library" }, tracks.map((t) => t.id), i);
  }

  async function shuffle(): Promise<void> {
    player.play({ kind: "mix" }, await everything());
  }
  more();
</script>

<LibraryHead page="songs">
  <button type="button" class="quiet" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" size={18} />Shuffle</button>
  <Sort {order} change={sortBy} />
</LibraryHead>
<SongTable {tracks} {more} columns={["cover", "album", "year", "format"]} play={(i) => { notices.attempt(play(i)); }} />

<style>
  .quiet {
    min-height: 38px;
    padding: 0 16px 0 13px;
  }
</style>
