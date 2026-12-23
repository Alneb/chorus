<script lang="ts" module>
  import type { Order as By } from "../lib/data";
  /** How the albums are listed stays while the app is open, so Back finds the list it left.
      `saved`: only the loved albums that aren't here as files. `span`: only these years, the latest first. */
  const chosen: { order: By; saved: boolean; span: { from: number; to: number } | null } = $state({ order: "name", saved: false, span: null });
</script>

<script lang="ts">
  import { untrack } from "svelte";
  // Albums or artists in a grid, more as you scroll.
  import { GRID, gridAlbums, gridArtists, messageOf, type Album, type AlbumList, type Artist, type Order } from "../lib/data";
  import { byOrder, deviceMusic } from "../lib/deviceMusic.svelte";
  import { count } from "../lib/format";
  import { offline } from "../lib/offline.svelte";
  import { prefs } from "../lib/prefs.svelte";
  import AlbumCard from "../lib/ui/AlbumCard.svelte";
  import ArtistCard from "../lib/ui/ArtistCard.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import { Pages } from "../lib/pages";
  import ListEnd from "../lib/ui/ListEnd.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Sort from "../lib/ui/Sort.svelte";
  import Where from "../lib/ui/Where.svelte";
  import Years from "../lib/ui/Years.svelte";

  const { kind }: { kind: "albums" | "artists" } = $props();
  const { order, saved, span } = $derived(chosen);
  let albums: readonly Album[] = $state.raw([]);
  let artists: readonly Artist[] = $state.raw([]);
  let done = $state(false);
  let end: HTMLElement | undefined = $state();

  /** Away from the server only this device's music plays. */
  const where = $derived(offline.available && offline.away ? "device" : prefs.where === "device" && !offline.available ? "all" : prefs.where);
  const here = $derived(where !== "device" ? [] : byOrder(deviceMusic.albums, order, (a) => ({ name: a.name, artist: a.artist, year: a.year, length: a.songs })));
  deviceMusic.follow();

  function asked(): AlbumList | `all ${AlbumList}` {
    if (saved) return "saved";
    const list: AlbumList = span === null ? order : `${span.from}-${span.to}`;
    return where === "server" ? list : `all ${list}`;
  }
  /** How much of an album the server has, where that isn't all. */
  const partly = (a: Album): string | undefined =>
    where === "server" && a.files !== null && a.files !== undefined && a.files < a.track_count ? `${a.artist} · ${String(a.files)} of ${String(a.track_count)} on the server` : undefined;

  const ofAlbums = new Pages<Album>({
    read: async (offset) => {
      const list = asked();
      const items = await gridAlbums(list, offset);
      return { items, last: items.length < GRID || list.endsWith("random") };
    },
    last: () => gridAlbums.last(asked()),
    show: (items, all) => { [albums, done] = [items, all]; },
  });
  const ofArtists = new Pages<Artist>({
    read: async (offset) => {
      const items = await gridArtists(offset, where !== "server");
      return { items, last: items.length < GRID };
    },
    last: () => gridArtists.last(where !== "server"),
    show: (items, all) => { [artists, done] = [items, all]; },
  });
  const pages = $derived(kind === "albums" ? ofAlbums : ofArtists);

  /** Why the next rows couldn't be read. */
  let trouble: string | undefined = $state();
  async function reading(page: Promise<void>): Promise<void> {
    trouble = undefined;
    await page.catch((e: unknown) => { trouble = messageOf(e); });
  }

  const nothing = $derived.by(() => {
    if (saved) return "No saved albums yet. Open an album you don’t have and press its heart.";
    if (span !== null) return "No album of these years is here.";
    if (where === "server") return `No ${kind === "albums" ? "album" : "artist"} is on the server as files. “All” also shows what streams.`;
    return "Your library is empty. Add a music folder on the server and scan it.";
  });

  function sortBy(o: Order): void {
    chosen.order = o;
    again();
  }

  function again(): void {
    done = false;
    void reading(pages.again());
  }
  let before = untrack(() => where);
  $effect(() => {
    if (where === before) return;
    before = where;
    if (where !== "device") again();
  });

  $effect(() => {
    if (end === undefined) return;
    const seen = new IntersectionObserver(
      (entries) => { void reading(pages.near(entries.at(-1)?.isIntersecting === true)); },
      { root: end.closest("[data-view]"), rootMargin: "600px" },
    );
    seen.observe(end);
    return () => {
      seen.disconnect();
    };
  });
</script>

<LibraryHead page={kind}>
  <Where />
  {#if kind === "albums"}
    {#if where !== "device"}<button type="button" class="quiet small" aria-pressed={saved} aria-label="Only saved albums" title="Albums you saved that aren’t here as files" onclick={() => { chosen.saved = !saved; again(); }}><Icon name="heart" fill={saved} size={18} /><span class="word">Saved</span></button>{/if}
    {#if where === "device" || !saved && span === null}<Sort {order} change={sortBy} />{/if}
  {/if}
</LibraryHead>
{#if kind === "albums" && !saved && where !== "device"}<Years {span} choose={(s) => { chosen.span = s; again(); }} />{/if}
<div class="grid">
  {#if where === "device"}
    {#if kind === "albums"}{#each here as a (a.id)}<AlbumCard album={a} note={`${a.artist} · ${count(a.songs, "song")}`} />{/each}
    {:else}{#each deviceMusic.artists as a (a.id)}<ArtistCard artist={a} />{/each}{/if}
  {:else if kind === "albums"}
    {#each albums as a (a.id)}<AlbumCard album={a} note={partly(a)} />{/each}
  {:else}
    {#each artists as a (a.id)}<ArtistCard artist={a} />{/each}
  {/if}
</div>
{#if where === "device"}{#if deviceMusic.songs.length === 0}<p>Nothing is on this device yet. Open an album, an artist or a playlist and press the arrow: its songs then play without a connection.</p>{/if}
{:else}<ListEnd waiting={!done && albums.length + artists.length === 0} {trouble} again={() => { void reading(pages.more()); }} nothing={done && albums.length + artists.length === 0 ? nothing : undefined} />{/if}
<div bind:this={end}></div>

<style>
  p {
    padding: 0 28px;
  }
</style>
