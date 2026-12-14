<script lang="ts">
  // Albums or artists in a grid, more as you scroll.
  import { api } from "../lib/api/client";
  import { must, type Album, type Artist, type Order } from "../lib/data";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { href } from "../lib/router.svelte";
  import { openMenu } from "../lib/ui/actions";
  import AlbumCard from "../lib/ui/AlbumCard.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Sort from "../lib/ui/Sort.svelte";
  import Years from "../lib/ui/Years.svelte";

  const { kind }: { kind: "albums" | "artists" } = $props();
  const SIZE = 60;
  let order: Order = $state("name");
  /** Only the loved albums that aren't here as files. */
  let saved = $state(false);
  /** Only these years, the latest first. */
  let span: { from: number; to: number } | null = $state(null);
  let albums: Album[] = $state.raw([]);
  let artists: Artist[] = $state.raw([]);
  let done = $state(false);
  let loading = false;
  let end: HTMLElement | undefined = $state();

  function asked(): { saved: boolean } | { from: number; to: number } | { order: Order } {
    if (saved) return { saved };
    return span ?? { order };
  }

  async function more(): Promise<void> {
    if (loading || done) return;
    loading = true;
    try {
      if (kind === "albums") {
        const { items } = must(await api.GET("/api/library/albums", { params: { query: { ...asked(), limit: SIZE, offset: albums.length } } }));
        albums = [...albums, ...items];
        done = items.length < SIZE || (order === "random" && !saved && span === null);
      } else {
        const { items } = must(await api.GET("/api/library/artists", { params: { query: { limit: SIZE, offset: artists.length } } }));
        artists = [...artists, ...items];
        done = items.length < SIZE;
      }
    } finally {
      loading = false;
    }
  }

  function sortBy(o: Order): void {
    order = o;
    again();
  }

  function again(): void {
    albums = [];
    done = false;
    notices.attempt(more());
  }

  $effect(() => {
    if (end === undefined) return;
    let near = false;
    const seen = new IntersectionObserver(
      (entries) => {
        near = entries.some((e) => e.isIntersecting);
        // A tall window may need several pages before the end leaves it.
        const fill = async (): Promise<void> => {
          while (near && !done) await more();
        };
        if (near) notices.attempt(fill());
      },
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
    {#each artists as a (a.id)}
      <a class="artist" href={href({ page: "artist", id: a.id })} oncontextmenu={(e) => { openMenu(e, { kind: "artist", artist: a }); }}>
        <span aria-hidden="true">{a.name.charAt(0).toUpperCase()}</span>
        <b class="cut">{a.name}</b><small>{count(a.album_count, "album")}</small>
      </a>
    {/each}
  {/if}
</div>
{#if done && saved && albums.length === 0}<p>No saved albums yet. Open an album you don’t have and press Save album.</p>
{:else if done && albums.length + artists.length === 0}<p>Your library is empty. Add a music folder on the server and scan it.</p>{/if}
<div bind:this={end}></div>

<style>
  .artist {
    text-align: center;
  }
  .artist span {
    display: grid;
    place-items: center;
    aspect-ratio: 1;
    margin-bottom: 9px;
    border-radius: 50%;
    background: color-mix(in oklab, var(--accent) 18%, var(--panel));
    color: var(--accent);
    font: var(--weight-title) 46px/1 var(--font-title);
  }
  .artist:hover span {
    background: color-mix(in oklab, var(--accent) 28%, var(--panel));
  }
  p {
    padding: 0 28px;
  }
</style>
