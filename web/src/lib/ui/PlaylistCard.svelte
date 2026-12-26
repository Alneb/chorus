<script lang="ts">
  import type { Playlist } from "../data";
  import { count } from "../format";
  import { isPinned } from "../playlists";
  import Card from "./Card.svelte";
  import PlaylistPicture from "./PlaylistPicture.svelte";
  const { playlist: p, size = 180 }: { playlist: Playlist; size?: number } = $props();
</script>

<Card of={{ kind: "playlist", playlist: p }} name={p.name} to={{ page: "playlist", id: p.id }} empty={p.entries === 0}>
  {#snippet picture()}<PlaylistPicture of={p} name={p.name} {size} />{/snippet}
  {isPinned(p) ? "Pinned · " : ""}{count(p.entries, "song")}{p.access === "owner" ? "" : ` · by ${p.owner}`}
</Card>
