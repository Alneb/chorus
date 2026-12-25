<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../lib/api/client";
  import { everything, messageOf, must, type Order, type Track } from "../lib/data";
  import { byOrder, deviceMusic } from "../lib/deviceMusic.svelte";
  import { playLoose } from "../lib/loose";
  import { notices } from "../lib/notices.svelte";
  import { offline } from "../lib/offline.svelte";
  import { player } from "../lib/player";
  import { begun } from "../lib/player/latest";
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
  /** Which reading of the list this is: a row of an older one is dropped. */
  let turn = 0;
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
    const [of, from, mine] = [order, where, turn];
    try {
      const { items } = must(await api.GET("/api/library/tracks", { params: { query: { order: of, all: from === "all", limit: SIZE, offset: tracks.length } } }));
      if (mine !== turn) return;
      tracks = [...tracks, ...items];
      done = items.length < SIZE || of === "random";
    } catch (e) {
      if (mine === turn) trouble = messageOf(e);
    } finally {
      if (mine === turn) loading = false;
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
    turn++;
    tracks = [];
    done = false;
    loading = false;
    retry();
  }

  /** What is on this device is a list; a song of the whole library is one by itself. */
  function play(i: number): void {
    if (where === "device") player.play({ kind: "tracks" }, shown.map((t) => t.id), i);
    else playLoose(shown.map((t) => t.id), i, { kind: "library" });
  }

  async function shuffle(): Promise<void> {
    if (where === "device") {
      player.play({ kind: "library" }, shuffled(shown.map((t) => t.id)));
      return;
    }
    const still = begun();
    const all = await everything();
    if (still()) player.play(all.from, all.tracks);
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
  <button type="button" class="quiet" aria-label="Shuffle" onclick={() => { notices.attempt(shuffle()); }}><Icon name="shuffle" size={18} /><span class="word">Shuffle</span></button>
  <Sort {order} change={sortBy} />
</LibraryHead>
<SongTable tracks={shown} {more} columns={["cover", "album", "year", "format"]} play={(i) => { play(i); }} />
{#if where === "device" && here.length === 0}<p>Nothing is on this device yet. Press the arrow of an album, an artist or a playlist.</p>{/if}
{#if where !== "device"}<ListEnd waiting={!done && tracks.length === 0} {trouble} again={retry} nothing={!done || tracks.length > 0 ? undefined : where === "server" ? "No song is on the server as a file. “All” also shows what streams." : "Your library is empty. Look for a song in Search: its heart keeps it here."} />{/if}

<style>
  p {
    padding: 0 var(--side);
  }
  .quiet {
    min-height: 38px;
    padding: 0 16px 0 13px;
  }
</style>
