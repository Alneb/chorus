<script lang="ts">
  import { bandcamp } from "../bandcamp.svelte";
  import type { Album } from "../data";
  import Card from "./Card.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import { artistTo } from "./links";
  import To from "./To.svelte";

  /** `owned`: says so, where albums that aren't here stand beside it. */
  const { album, note, owned = false }: { owned?: boolean; album: Pick<Album, "id" | "name" | "artist" | "cover_url"> & { artist_id?: Album["artist_id"] }; note?: string | undefined } = $props();
</script>

<Card of={{ kind: "album", album: { id: album.id, name: album.name, artist: album.artist, artist_id: album.artist_id ?? null } }} name={album.name} to={{ page: "album", id: album.id }}>
  {#snippet picture()}<Cover url={album.cover_url} name={album.name} size={180} />{/snippet}
  {#if note === undefined}<To to={artistTo(album.artist_id)}>{album.artist}</To>{:else}{note}{/if}
  {#if bandcamp.albums.get(album.id)?.state !== "done" && bandcamp.albums.has(album.id)}<span class="there">Bandcamp</span>{/if}
  {#if owned}<span class="owned" title="In your library" aria-label="In your library" role="img"><Icon name="check" size={13} /></span>{/if}
</Card>

<style>
  /* Bought there, and streaming from there. */
  .there {
    position: absolute;
    inset: 8px auto auto 8px;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--fill);
    color: var(--on-fill);
    font-size: 11px;
  }
  /* At the picture's corner: the card is what it is placed in. */
  .owned {
    position: absolute;
    inset: 8px 8px auto auto;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    background: var(--fill);
    color: var(--on-fill);
  }
</style>
