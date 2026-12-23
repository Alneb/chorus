<script lang="ts">
  // Every genre, or everyone who wrote a song: the same page with other rows.
  import { composers, genres } from "../lib/data";
  import { count } from "../lib/format";
  import { changes } from "../lib/changes.svelte";
  import { href, type Route } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { sorts } from "../lib/ui/sorting.svelte";
  const { what }: { what: "genres" | "composers" } = $props();
  let typed = $state("");

  interface Row { to: Route; name: string; songs: number; albums: number; picture: string | null | undefined }
  const rows = $derived(
    what === "genres"
      ? async (): Promise<Row[]> => (await genres()).map((g) => ({ ...g, picture: g.cover_url, to: { page: "genre", id: g.id } }))
      : async (): Promise<Row[]> => (await composers()).map((c) => ({ ...c, picture: c.picture_url, to: { page: "composer", id: c.id } })),
  );
</script>

<LibraryHead page={what}><input class="field" type="search" aria-label="Filter {what}" placeholder="Filter" bind:value={typed} /><SortBy view={what} /></LibraryHead>
<Load on={changes.library} load={rows}>
  {#snippet children(all)}
    {@const sought = typed.trim().toLowerCase()}
    {@const shown = sorts.arrange(what, all.filter((g) => g.name.toLowerCase().includes(sought)), (g) => ({ title: g.name, songs: g.songs }))}
    <ul class:capital={what === "genres"}>
      {#each shown as g (href(g.to))}
        <li><a href={href(g.to)}><Cover url={g.picture} name={g.name} size={48} round={what === "composers"} /><span class="names"><b class="cut">{g.name}</b><small>{count(g.songs, "song")} · {count(g.albums, "album")}</small></span></a></li>
      {:else}
        <li class="none">{all.length === 0 ? `None of your files names a ${what === "genres" ? "genre" : "composer"}.` : "Nothing of that name."}</li>
      {/each}
    </ul>
  {/snippet}
</Load>

<style>
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
    gap: 10px;
    padding: 4px 28px 28px;
  }
  a {
    display: grid;
    grid-template-columns: 48px 1fr;
    gap: 12px;
    align-items: center;
    padding: 9px 12px 9px 9px;
    border-radius: var(--radius-control);
    background: var(--hover);
  }
  a:hover {
    background: color-mix(in oklab, var(--accent) 18%, var(--panel));
  }
  .capital b::first-letter {
    text-transform: uppercase;
  }
  .names {
    display: grid;
    min-width: 0;
  }
  b {
    display: block;
  }
  .none {
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    .field {
      width: 128px;
    }
    ul {
      padding-inline: 18px;
    }
  }
</style>
