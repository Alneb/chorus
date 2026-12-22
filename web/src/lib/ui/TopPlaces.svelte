<script lang="ts">
  // The wide layout's places: one line between the player and the page, which has the window's width.
  import { offline } from "../offline.svelte";
  import { href } from "../router.svelte";
  import type { Me } from "../session";
  import Keeping from "./Keeping.svelte";
  import Mark from "./Mark.svelte";
  import { current, libraryPlaces, mainPlaces, type Place } from "./places";
  const { me }: { me: Me } = $props();
  const all: Place[] = $derived([...mainPlaces(), ...(offline.away ? [] : [...libraryPlaces(), [{ page: "playlists" }, "Playlists", "list"] satisfies Place])]);
</script>

<nav aria-label="Places">
  <a class="brand" href="/" aria-label="chorus"><Mark size={27} /></a>
  <div class="line">
    {#each all as [route, label] (label)}<a class="place" href={href(route)} aria-current={current(route) ? "page" : undefined}>{label}</a>{/each}
  </div>
  <Keeping {me} />
</nav>

<style>
  nav {
    display: flex;
    align-items: center;
    gap: 14px;
    height: 48px;
    padding: 0 16px 4px 20px;
  }
  .brand {
    flex: none;
  }
  .line {
    display: flex;
    flex: 1;
    gap: 2px;
    overflow-x: auto;
    scrollbar-width: none;
  }
  .place {
    display: flex;
    align-items: center;
    flex: none;
    height: 36px;
    padding: 0 12px;
    border-radius: 18px;
    color: var(--ink-soft);
    font-weight: 600;
  }
  .place:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .place[aria-current] {
    background: color-mix(in oklab, var(--ink) 13%, transparent);
    color: var(--ink);
    font-weight: 700;
  }
</style>
