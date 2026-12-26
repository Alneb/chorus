<script lang="ts">
  // A song's names as two lines, each a link (links.ts): its title over "artist · album". The one
  // way the queue, the side panel, the home page and the history name a song.
  import type { Track } from "../data";
  import { albumTo, artistTo, songTo } from "./links";
  import Explicit from "./Explicit.svelte";
  import Source from "./Source.svelte";
  import Title from "./Title.svelte";
  import To from "./To.svelte";
  interface Props {
    t: Pick<Track, "title" | "recording" | "artist" | "artist_id" | "album" | "album_id" | "explicit">;
    /** Its album after the artist. */
    album?: boolean;
    /** Where it plays from, before the artist: for rows that don't say it elsewhere. */
    from?: Pick<Track, "id" | "recording" | "streamed" | "also_streams">;
  }
  const { t, album = true, from }: Props = $props();
</script>

<span class="names">
  <b class="cut"><To to={songTo(t.recording)}><Title text={t.title} /></To></b>
  <small class="cut">{#if t.explicit === true}<span class="from"><Explicit of /></span>{/if}{#if from !== undefined}<span class="from"><Source streamed={from.streamed} also={from.also_streams} track={from.id} song={from.recording} /></span>{/if}<To to={artistTo(t.artist_id)}>{t.artist}</To>{#if album}&nbsp;· <To to={albumTo(t.album_id)}>{t.album}</To>{/if}</small>
</span>

<style>
  .names {
    display: grid;
    min-width: 0;
  }
  .from {
    margin-inline-end: 6px;
  }
  small {
    color: var(--ink-soft);
  }
</style>
