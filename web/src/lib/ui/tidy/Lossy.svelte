<script lang="ts">
  // Albums none of whose files is lossless.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { must } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { want } from "../../wanted";
  import Load from "../Load.svelte";
  import AlbumLine from "./AlbumLine.svelte";
  import FirstFew from "./FirstFew.svelte";
  type Lossy = Schemas["LossyAlbumDto"];
  const load = async (): Promise<Lossy[]> => must(await api.GET("/api/library/lossy", { params: { query: { limit: 200 } } }));
  const said = (a: Lossy): string =>
    [count(a.songs, "song"), a.kbps === null || a.kbps === undefined ? "" : `from ${a.kbps} kbps`, a.plays === 0 ? "never played" : count(a.plays, "play")].filter((x) => x !== "").join(" · ");
</script>

<Load on={changes.library} {load}>
  {#snippet children(albums)}
    {#if albums.length === 0}
      <p>No album of three songs or more is here in lossy files only.</p>
    {:else}
      <FirstFew of={albums}>{#snippet row(a)}<AlbumLine album={a.album} said={said(a)}>{#snippet act()}<button type="button" class="quiet small" aria-label="Want {a.album.name} in better quality" onclick={() => { notices.attempt(want(`chorus:${a.album.id}`)); }}>Want</button>{/snippet}</AlbumLine>{/snippet}</FirstFew>
    {/if}
  {/snippet}
</Load>

<style>
  p {
    color: var(--ink-soft);
  }
</style>
