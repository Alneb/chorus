<script lang="ts">
  // A series of albums: those of it that are here, by their numbers.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { series } from "../lib/data";
  import AlbumCard from "../lib/ui/AlbumCard.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  const { id }: { id: string } = $props();
  const under = ({ album: a, number }: Schemas["SeriesAlbumDto"]): string => [number, a.artist, a.year].filter((x) => x !== null && x !== undefined).join(" · ");
</script>

<Load on={changes.library} load={() => series(id)} last={() => series.last(id)}>
  {#snippet children(s)}
    <PageHead title={s.name} />
    <div class="grid">
      {#each s.albums as a (a.album.id)}<AlbumCard album={a.album} note={under(a)} />{/each}
    </div>
    {#if s.albums.length === 0}<p class="none">No album of this series is in your library.</p>{/if}
  {/snippet}
</Load>

<style>
  .none {
    padding-inline: var(--side);
    color: var(--ink-soft);
  }
</style>
