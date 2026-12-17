<script lang="ts">
  // A song's names as two lines, each a link (links.ts): its title over "artist · album". The one
  // way the queue, the side panel, the home page and the history name a song.
  import type { Track } from "../data";
  import { albumTo, artistTo, songTo } from "./links";
  import Latin from "./Latin.svelte";
  import To from "./To.svelte";
  interface Props {
    t: Pick<Track, "title" | "recording" | "artist" | "artist_id" | "album" | "album_id">;
    /** Its album after the artist. */
    album?: boolean;
  }
  const { t, album = true }: Props = $props();
</script>

<span class="names">
  <b class="cut"><To to={songTo(t.recording)}>{t.title}<Latin text={t.title} /></To></b>
  <small class="cut"><To to={artistTo(t.artist_id)} artist={t.artist}>{t.artist}</To>{#if album}&nbsp;· <To to={albumTo(t.album_id)}>{t.album}</To>{/if}</small>
</span>

<style>
  .names {
    display: grid;
    min-width: 0;
  }
  small {
    color: var(--ink-soft);
  }
</style>
