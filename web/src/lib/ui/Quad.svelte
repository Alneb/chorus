<script lang="ts">
  // A playlist's picture: its first four covers, or one when there are fewer.
  import type { Track } from "../data";
  import Cover from "./Cover.svelte";
  const { tracks, name, size }: { tracks: readonly Track[]; name: string; size: number } = $props();
  const covers = $derived([
    ...new Set(tracks.map((t) => t.cover_url).filter((u): u is string => u !== null && u !== undefined)),
  ]);
</script>

{#if covers.length >= 4}
  <span class="quad">
    {#each covers.slice(0, 4) as url (url)}<Cover {url} {name} size={size / 2} />{/each}
  </span>
{:else}
  <Cover url={covers[0]} {name} {size} />
{/if}

<style>
  .quad {
    display: grid;
    grid-template-columns: 1fr 1fr;
    width: 100%;
    overflow: hidden;
    border-radius: var(--cover-radius, var(--radius-cover));
    --cover-radius: 0;
  }
</style>
