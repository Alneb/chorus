<script lang="ts">
  // An artist: their picture, round, over their name; the letter where there is none.
  import type { Artist } from "../data";
  import { count } from "../format";
  import Card from "./Card.svelte";
  import Cover from "./Cover.svelte";
  const { artist, size = 180 }: { artist: Artist; size?: number } = $props();
</script>

<Card of={{ kind: "artist", artist }} name={artist.name} to={{ page: "artist", id: artist.id }} round>
  {#snippet picture()}<Cover url={artist.picture_url} name={artist.name} {size} round />{/snippet}
  {artist.album_count > 0 ? count(artist.album_count, "album") : "Artist"}
</Card>
