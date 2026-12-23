<script lang="ts">
  // A row of albums that scrolls sideways.
  import type { Snippet } from "svelte";
  import type { Album } from "../data";
  import type { FoundCard } from "../found";
  import { href } from "../router.svelte";
  import AlbumCard from "./AlbumCard.svelte";
  import FoundOne from "./FoundOne.svelte";
  interface Props {
    title: string;
    note?: string;
    albums: readonly Album[];
    /** What stands under the nth album in place of its artist. */
    under?: (index: number) => string | undefined;
    act?: Snippet;
    /** Albums that aren't here, after the ones that are. */
    more?: readonly FoundCard[];
  }
  const { title, note = "", albums, under, act, more = [] }: Props = $props();
  /** Other albums are shown from the first one on. */
  let row: HTMLElement | undefined = $state();
  const first = $derived(albums[0]?.id);
  $effect(() => { if (first !== undefined && row !== undefined) row.scrollLeft = 0; });
</script>

{#if albums.length + more.length > 0}
  <section>
    <h2>{title} {#if note !== ""}<small>{note}</small>{/if} {@render act?.()}</h2>
    <div class="shelf" bind:this={row}>
      {#each albums as a, i (a.id)}<AlbumCard album={a} note={under?.(i)} owned={more.length > 0} />{/each}
      {#each more as c (href(c.to))}<FoundOne card={c} />{/each}
    </div>
  </section>
{/if}

<style>
  section {
    padding: 14px 0 10px;
  }
  h2 {
    display: flex;
    align-items: baseline;
    padding: 0 28px;
    margin-bottom: 12px;
  }
  h2 > :global(button) {
    margin-inline-start: auto;
  }
  small {
    margin-inline: 10px 12px;
    font-weight: 450;
  }
  .shelf {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 158px;
    gap: 18px;
    overflow-x: auto;
    padding: 2px 28px 10px;
    scroll-padding-inline: 28px;
    scroll-snap-type: x proximity;
    scrollbar-width: none;
  }
  .shelf > :global(*) {
    scroll-snap-align: start;
  }
  @media (max-width: 720px) {
    /* The note goes under the title; the button keeps to one line beside them. */
    h2 {
      display: grid;
      grid-template-columns: 1fr auto;
      align-items: center;
      padding-inline: 18px;
    }
    h2 > :global(button) {
      grid-area: 1 / 2 / 3;
      white-space: nowrap;
    }
    small {
      grid-row: 2;
      margin: 0;
    }
    .shelf {
      grid-auto-columns: 140px;
      gap: 12px;
      padding-inline: 18px;
      scroll-padding-inline: 18px;
    }
  }
</style>
