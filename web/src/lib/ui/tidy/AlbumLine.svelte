<script lang="ts">
  // An album in a list for tidying: its cover, its name and artist, what is said of it, and what to do.
  import type { Snippet } from "svelte";
  import type { Album } from "../../data";
  import Cover from "../Cover.svelte";
  import { albumTo, artistTo } from "../links";
  import To from "../To.svelte";
  const { album, beside = "", said, act }: { album: Album; beside?: string; said: string; act?: Snippet } = $props();
</script>

<li>
  <Cover url={album.cover_url} name={album.name} size={46} />
  <span>
    <b class="cut"><To to={albumTo(album.id)}>{album.name}</To></b>
    <small class="cut"><To to={artistTo(album.artist_id)} artist={album.artist}>{album.artist}</To>{beside}</small>
    <small>{said}</small>
  </span>
  {@render act?.()}
</li>

<style>
  li {
    display: grid;
    grid-template-columns: 46px minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
    padding-block: 8px;
  }
  span {
    display: grid;
    min-width: 0;
  }
  small {
    color: var(--ink-soft);
  }
</style>
