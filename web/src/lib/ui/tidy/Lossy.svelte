<script lang="ts">
  // Albums none of whose files is lossless.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must } from "../../data";
  import { count } from "../../format";
  import Load from "../Load.svelte";
  import AlbumLine from "./AlbumLine.svelte";
  type Lossy = Schemas["LossyAlbumDto"];
  const FIRST = 10;
  const load = async (): Promise<Lossy[]> => must(await api.GET("/api/library/lossy", { params: { query: { limit: 200 } } }));
  let all = $state(false);
  const said = (a: Lossy): string =>
    [count(a.songs, "song"), a.kbps === null || a.kbps === undefined ? "" : `from ${a.kbps} kbps`, a.plays === 0 ? "never played" : count(a.plays, "play")].filter((x) => x !== "").join(" · ");
</script>

<Load on={changes.library} {load}>
  {#snippet children(albums)}
    {#if albums.length === 0}
      <p>No album of three songs or more is here in lossy files only.</p>
    {:else}
      <ul>
        {#each all ? albums : albums.slice(0, FIRST) as a (a.album.id)}
          <AlbumLine album={a.album} said={said(a)} />
        {/each}
      </ul>
      {#if albums.length > FIRST}<button type="button" class="quiet small" aria-expanded={all} onclick={() => { all = !all; }}>{all ? "Show less" : "See more"}</button>{/if}
    {/if}
  {/snippet}
</Load>

<style>
  p {
    color: var(--ink-soft);
  }
</style>
