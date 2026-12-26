<script lang="ts">
  // An artist's albums under one title, a kind at a time, its filter and sort plain words at the right
  // (owner, 2026-12-16; Spotify's). The first rows show; the rest come with "Show all".
  import { SHELVES, type Elsewhere, type Mine, type Shelf } from "../discography";
  import { prefs } from "../prefs.svelte";
  import { href } from "../router.svelte";
  import AlbumCard from "./AlbumCard.svelte";
  import Kinds from "./Kinds.svelte";
  import FoundOne from "./FoundOne.svelte";
  import OwnedOnly from "./OwnedOnly.svelte";
  import SortBy from "./SortBy.svelte";
  import { sorts } from "./sorting.svelte";
  /** `name`: the artist's, left out under their own albums. */
  interface Props { name: string; albums: readonly Mine[]; elsewhere: readonly Elsewhere[] }
  const { name, albums, elsewhere }: Props = $props();
  const FIRST = 12;

  let picked: Shelf = $state(SHELVES[0]);
  let whole = $state(false);
  // Without any album here the rest is what the page has to show.
  const only = $derived(prefs.ownedOnly && albums.length > 0);
  const all = $derived(sorts.arrange<Mine | Elsewhere>("artist", only ? albums : [...albums, ...elsewhere], (x) => ({ title: x.title, year: x.year, added: x.added })));
  const shelves = $derived(SHELVES.map((s) => ({ s, of: all.filter((x) => x.shelf === s) })).filter((x) => x.of.length > 0));
  const here = $derived(shelves.find((x) => x.s === picked) ?? shelves[0]);
</script>

{#if here !== undefined}
  <section>
    <div class="bar">
      <h2>Discography</h2>
      <div class="views">
        {#if albums.length > 0}<OwnedOnly />{/if}
        <SortBy view="artist" />
      </div>
    </div>
    {#if shelves.length > 1}
      <Kinds label="Kind of album" kinds={shelves.map((x) => ({ is: x.s, many: x.of.length }))} picked={here.s} pick={(kind) => { picked = kind; whole = false; }} />
    {/if}
    <div class="grid">
      {#each whole ? here.of : here.of.slice(0, FIRST) as x ("id" in x ? x.id : href(x.to))}{#if "id" in x}<AlbumCard album={x} owned={elsewhere.length > 0 && !only} note={x.artist === name ? String(x.year ?? "") : [x.year, x.artist].filter((y) => y !== null).join(" · ")} />{:else}<FoundOne card={x} />{/if}{/each}
    </div>
    {#if here.of.length > FIRST}<button type="button" class="rest" aria-expanded={whole} onclick={() => { whole = !whole; }}>{whole ? "Show less" : `Show all ${String(here.of.length)}`}</button>{/if}
  </section>
{/if}

<style>
  section {
    padding-top: 14px;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 4px 18px;
    padding: 0 var(--side);
  }
  .views {
    display: flex;
    gap: 18px;
    margin-inline-start: auto;
  }
  .views :global(.quiet) {
    padding: 0;
    background: none;
    color: var(--ink-soft);
  }
  .views :global(.quiet:hover) {
    color: var(--ink);
  }
  .rest {
    min-height: 44px;
    margin: 0 var(--side) 12px;
    color: var(--ink-soft);
    font-weight: 650;
  }
  .rest:hover {
    color: var(--ink);
  }
  @media (max-width: 720px) {
    .views {
      gap: 0;
      margin-inline-end: -10px;
    }
    .views :global(.quiet:has(.word)) {
      justify-content: center;
      width: 44px;
      min-height: 44px;
    }
    .views :global(.word) {
      display: none;
    }
  }
</style>
