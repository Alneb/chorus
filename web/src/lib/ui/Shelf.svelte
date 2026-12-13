<script lang="ts">
  // A row of albums that scrolls sideways.
  import type { Snippet } from "svelte";
  import type { Album } from "../data";
  import AlbumCard from "./AlbumCard.svelte";
  interface Props {
    title: string;
    note?: string;
    albums: readonly Album[];
    /** What stands under the nth album in place of its artist. */
    under?: (index: number) => string | undefined;
    act?: Snippet;
  }
  const { title, note = "", albums, under, act }: Props = $props();
</script>

{#if albums.length > 0}
  <section>
    <h2>{title} {#if note !== ""}<small>{note}</small>{/if} {@render act?.()}</h2>
    <div class="shelf">
      {#each albums as a, i (a.id)}<AlbumCard album={a} note={under?.(i)} />{/each}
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
    padding: 6px 13px;
    font-size: 13px;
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
    h2 {
      padding-inline: 18px;
    }
    .shelf {
      grid-auto-columns: 140px;
      gap: 12px;
      padding-inline: 18px;
      scroll-padding-inline: 18px;
    }
  }
</style>
