<script lang="ts">
  // A row of albums that scrolls sideways.
  import type { Album } from "../data";
  import AlbumCard from "./AlbumCard.svelte";
  const { title, note = "", albums }: { title: string; note?: string; albums: readonly Album[] } = $props();
</script>

{#if albums.length > 0}
  <section>
    <h2>{title} {#if note !== ""}<small>{note}</small>{/if}</h2>
    <div class="shelf">
      {#each albums as a (a.id)}<AlbumCard album={a} />{/each}
    </div>
  </section>
{/if}

<style>
  section {
    padding: 14px 0 10px;
  }
  h2 {
    padding: 0 28px;
    margin-bottom: 12px;
  }
  small {
    margin-inline-start: 8px;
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
