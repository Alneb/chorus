<script lang="ts">
  // Albums or artists in a grid, more as you scroll.
  import { GRID, gridAlbums, gridArtists, type Album, type AlbumList, type Artist, type Order } from "../lib/data";
  import { notices } from "../lib/notices.svelte";
  import AlbumCard from "../lib/ui/AlbumCard.svelte";
  import ArtistCard from "../lib/ui/ArtistCard.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import { Pages } from "../lib/pages";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Sort from "../lib/ui/Sort.svelte";
  import Years from "../lib/ui/Years.svelte";

  const { kind }: { kind: "albums" | "artists" } = $props();
  let order: Order = $state("name");
  /** Only the loved albums that aren't here as files. */
  let saved = $state(false);
  /** Only these years, the latest first. */
  let span: { from: number; to: number } | null = $state(null);
  let albums: readonly Album[] = $state.raw([]);
  let artists: readonly Artist[] = $state.raw([]);
  let done = $state(false);
  let end: HTMLElement | undefined = $state();

  function asked(): AlbumList {
    if (saved) return "saved";
    return span === null ? order : `${span.from}-${span.to}`;
  }

  const ofAlbums = new Pages<Album>({
    read: async (offset) => {
      const list = asked();
      const items = await gridAlbums(list, offset);
      return { items, last: items.length < GRID || list === "random" };
    },
    last: () => gridAlbums.last(asked()),
    show: (items, all) => { [albums, done] = [items, all]; },
  });
  const ofArtists = new Pages<Artist>({
    read: async (offset) => {
      const items = await gridArtists(offset);
      return { items, last: items.length < GRID };
    },
    last: () => gridArtists.last(),
    show: (items, all) => { [artists, done] = [items, all]; },
  });
  const pages = $derived(kind === "albums" ? ofAlbums : ofArtists);

  function sortBy(o: Order): void {
    order = o;
    again();
  }

  function again(): void {
    done = false;
    notices.attempt(ofAlbums.again());
  }

  $effect(() => {
    if (end === undefined) return;
    const seen = new IntersectionObserver(
      (entries) => { notices.attempt(pages.near(entries.at(-1)?.isIntersecting === true)); },
      { root: end.closest("[data-view]"), rootMargin: "600px" },
    );
    seen.observe(end);
    return () => {
      seen.disconnect();
    };
  });
</script>

<LibraryHead page={kind}>
  {#if kind === "albums"}
    <button type="button" class="quiet small" aria-pressed={saved} title="Albums you saved that aren’t here as files" onclick={() => { saved = !saved; again(); }}><Icon name="heart" fill={saved} size={16} />Saved</button>
    {#if !saved && span === null}<Sort {order} change={sortBy} />{/if}
  {/if}
</LibraryHead>
{#if kind === "albums" && !saved}<Years {span} choose={(s) => { span = s; again(); }} />{/if}
<div class="grid">
  {#if kind === "albums"}
    {#each albums as a (a.id)}<AlbumCard album={a} />{/each}
  {:else}
    {#each artists as a (a.id)}<ArtistCard artist={a} />{/each}
  {/if}
</div>
{#if done && saved && albums.length === 0}<p>No saved albums yet. Open an album you don’t have and press Save album.</p>
{:else if done && albums.length + artists.length === 0}<p>Your library is empty. Add a music folder on the server and scan it.</p>{/if}
<div bind:this={end}></div>

<style>
  p {
    padding: 0 28px;
  }
</style>
