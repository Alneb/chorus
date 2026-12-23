<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../lib/api/client";
  import { around, everything, messageOf, must, type Order, type Track } from "../lib/data";
  import { byOrder, deviceMusic } from "../lib/deviceMusic.svelte";
  import { notices } from "../lib/notices.svelte";
  import { offline } from "../lib/offline.svelte";
  import { player } from "../lib/player";
  import { prefs } from "../lib/prefs.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import ListEnd from "../lib/ui/ListEnd.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import Sort from "../lib/ui/Sort.svelte";
  import Where from "../lib/ui/Where.svelte";

  const SIZE = 200;
  let order: Order = $state("name");
  let tracks: Track[] = $state.raw([]);
  let done = $state(false);
  let loading = false;
  /** Why the next rows couldn't be read. */
  let trouble: string | undefined = $state();
  /** Away from the server only this device's music plays. */
  const where = $derived(offline.available && offline.away ? "device" : prefs.where === "device" && !offline.available ? "all" : prefs.where);
  const here = $derived(where === "device" ? byOrder(deviceMusic.songs, order, (t) => ({ name: t.title, artist: t.artist, year: t.year, length: t.duration_ms ?? 0 })) : []);
  const shown = $derived(where === "device" ? here : tracks);
  deviceMusic.follow();

  async function load(): Promise<void> {
    if (loading || done || where === "device") return;
    loading = true;
    const [of, from] = [order, where];
    try {
      const { items } = must(await api.GET("/api/library/tracks", { params: { query: { order: of, all: from === "all", limit: SIZE, offset: tracks.length } } }));
      if (of !== order || from !== where) return;
      tracks = [...tracks, ...items];
      done = items.length < SIZE || of === "random";
    } catch (e) {
      if (of === order && from === where) trouble = messageOf(e);
    } finally {
      if (of === order && from === where) loading = false;
    }
  }
  const more = (): void => {
    if (trouble === undefined) void load();
  };
  function retry(): void {
    trouble = undefined;
    more();
  }

  function sortBy(o: Order): void {
    order = o;
    again();
  }
  function again(): void {
    tracks = [];
    done = false;
    loading = false;
    retry();
  }

  /** The whole list from this song on, not only the rows on the page. */
  async function play(i: number): Promise<void> {
    const song = shown[i];
    if (song === undefined) return;
    if (where === "device") {
      player.play({ kind: "tracks" }, shown.map((t) => t.id), i);
      return;
    }
    const all = done || order === "random" ? undefined : await around(song.id, i, order, where === "all");
    if (all !== undefined) player.play({ kind: "library" }, all.tracks, all.at);
    else player.play({ kind: "library" }, tracks.map((t) => t.id), i);
  }

  async function shuffle(): Promise<void> {
    const all = where === "device" ? shown.map((t) => t.id) : await everything();
    player.play({ kind: "mix" }, where === "device" ? shuffled(all) : all);
  }
  function shuffled<T>(of: readonly T[]): T[] {
    return of.map((v) => ({ v, at: Math.random() })).toSorted((a, b) => a.at - b.at).map(({ v }) => v);
  }
  // The first read, and another whenever another part is chosen.
  $effect(() => {
    void where;
    untrack(again);
  });
</script>

<LibraryHead page="songs">
  <Where />
  <button type="button" class="quiet" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" size={18} />Shuffle</button>
  <Sort {order} change={sortBy} />
</LibraryHead>
<SongTable tracks={shown} {more} columns={["cover", "album", "year", "format"]} play={(i) => { notices.attempt(play(i)); }} />
{#if where === "device" && here.length === 0}<p>Nothing is on this device yet. Open an album, an artist or a playlist and press the arrow: its songs then play without a connection.</p>{/if}
{#if where !== "device"}<ListEnd waiting={!done && tracks.length === 0} {trouble} again={retry} nothing={!done || tracks.length > 0 ? undefined : where === "server" ? "No song is on the server as a file. “All” also shows what streams." : "Your library is empty. Add a music folder on the server and scan it."} />{/if}

<style>
  p {
    padding: 0 28px;
  }
  .quiet {
    min-height: 38px;
    padding: 0 16px 0 13px;
  }
</style>
