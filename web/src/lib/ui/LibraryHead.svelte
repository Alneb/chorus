<script lang="ts">
  // The library's title. On a phone its four parts are tabs, since there is no side bar.
  import type { Snippet } from "svelte";
  import { offline } from "../offline.svelte";
  import { standing } from "../standing.svelte";
  import { pageName } from "./pageName.svelte";
  import { openInSight } from "./tabs";
  const { page, title, children }: { page: "albums" | "artists" | "songs" | "loved" | "genres" | "composers" | "playlists"; title?: string | undefined; children?: Snippet } = $props();
  const parts = { albums: "Albums", artists: "Artists", songs: "Songs", loved: "Loved", genres: "Genres", composers: "Composers", playlists: "Playlists" };
  const shown = $derived(Object.entries(parts).filter(([id]) => !standing.guest || id === "loved" || id === "playlists"));
</script>

<header>
  <h1 class="cut" {@attach pageName.is(title ?? parts[page])}>{title ?? parts[page]}</h1>
  {#if children !== undefined}<div class="acts">{@render children()}</div>{/if}
</header>
<!-- A guest has both places below; the way to the device's own music is here. -->
{#if !standing.guest || offline.available}<nav aria-label="Library" {@attach openInSight}>
  {#if offline.available && standing.guest}<a href="/device">On this device</a>{/if}
  {#each shown as [id, label] (id)}
    <a href="/{id}" aria-current={id === page ? "page" : undefined}>{label}</a>
  {/each}
</nav>{/if}

<style>
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 26px 28px 14px;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
  nav {
    display: none;
  }
  @media (max-width: 720px) {
    /* The buttons stand beside the title, as icons where they have a `word`. */
    header {
      flex-wrap: wrap;
      gap: 12px 4px;
      padding: 22px 18px 12px;
    }
    .acts {
      display: contents;
    }
    .acts :global(.quiet:has(.word)) {
      justify-content: center;
      width: 44px;
      min-height: 44px;
      padding: 0;
      background: none;
    }
    /* A field to type in has a line of its own: the title was cut to its first letter beside it. */
    .acts :global(.find) {
      order: 1;
      flex: 1 0 100%;
    }
    .acts :global(.word) {
      display: none;
    }
    h1 {
      flex: 1;
      font-size: 34px;
    }
    nav {
      display: flex;
      overflow-x: auto;
      scrollbar-width: none;
      margin: 0 18px 14px;
      padding: 3px;
      border-radius: var(--radius-control);
      background: var(--hover);
    }
    a {
      display: grid;
      place-items: center;
      flex: 1 0 auto;
      height: 44px;
      padding: 0 12px;
      border-radius: 8px;
      color: var(--ink-soft);
      font-size: 14px;
      font-weight: 600;
    }
    a[aria-current] {
      background: var(--panel);
      color: var(--ink);
    }
  }
</style>
