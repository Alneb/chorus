<script lang="ts">
  // A record label: the library's albums on it, the latest first, more as you scroll.
  import { GRID, labelAlbums, messageOf, type Album } from "../lib/data";
  import { Pages } from "../lib/pages";
  import AlbumCard from "../lib/ui/AlbumCard.svelte";
  import ListEnd from "../lib/ui/ListEnd.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  /** One label for as long as the page is open. */
  const { name }: { name: string } = $props();

  let albums: readonly Album[] = $state.raw([]);
  let done = $state(false);
  let end: HTMLElement | undefined = $state();
  /** Why the next rows couldn't be read. */
  let trouble: string | undefined = $state();
  const pages = new Pages<Album>({
    read: async (offset) => {
      const items = await labelAlbums(name, offset);
      return { items, last: items.length < GRID };
    },
    last: () => labelAlbums.last(name),
    show: (items, all) => { [albums, done] = [items, all]; },
  });
  async function reading(page: Promise<void>): Promise<void> {
    trouble = undefined;
    await page.catch((e: unknown) => { trouble = messageOf(e); });
  }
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
  const under = (a: Album): string => (a.year === null || a.year === undefined ? a.artist : `${a.artist} · ${String(a.year)}`);
</script>

<PageHead title={name} />
<div class="grid">
  {#each albums as a (a.id)}<AlbumCard album={a} note={under(a)} />{/each}
</div>
<ListEnd waiting={!done && albums.length === 0} {trouble} again={() => { void reading(pages.more()); }} nothing={done && albums.length === 0 ? "No album on this label is in your library." : undefined} />
<div bind:this={end}></div>
