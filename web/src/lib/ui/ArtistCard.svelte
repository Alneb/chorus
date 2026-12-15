<script lang="ts">
  // An artist: their picture, round, over their name. The picture is asked for apart (the lists
  // name artists without one), and the letter stands until it is here.
  import { artistInfo, type Artist } from "../data";
  import { count } from "../format";
  import { href } from "../router.svelte";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  const { artist, size = 158 }: { artist: Artist; size?: number } = $props();
  let face: string | undefined = $state();
  $effect(() => {
    let current = true;
    void artistInfo(artist.id).then((i) => { if (current) face = i.picture?.url ?? undefined; }, () => undefined);
    return () => { current = false; };
  });
</script>

<a class="artist" href={href({ page: "artist", id: artist.id })}>
  <Cover url={face} name={artist.name} {size} round />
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
