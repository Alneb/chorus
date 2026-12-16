<script lang="ts">
  // An artist: their picture, round, over their name; the letter where there is none.
  import type { Artist } from "../data";
  import { count } from "../format";
  import { href } from "../router.svelte";
  import { openMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  const { artist, size = 180 }: { artist: Artist; size?: number } = $props();
</script>

<a class="artist" href={href({ page: "artist", id: artist.id })} oncontextmenu={(e) => { openMenu(e, { kind: "artist", artist }); }}>
  <Cover url={artist.picture_url} name={artist.name} {size} round />
  <b class="cut">{artist.name}<Latin text={artist.name} /></b>
  <small>{artist.album_count > 0 ? count(artist.album_count, "album") : "Artist"}</small>
</a>

<style>
  .artist {
    display: block;
    min-width: 0;
    text-align: center;
  }
  b {
    margin-top: 10px;
  }
  .artist:hover b {
    text-decoration: underline;
  }
</style>
