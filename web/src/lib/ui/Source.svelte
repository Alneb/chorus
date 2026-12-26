<script lang="ts">
  // Where a song plays from (owner, 2026-12-14, item 5): a file of the library, or a streaming service
  // and which one: a disc or the stream mark, as the format cell first drew them. One mark on every song row, as Plexamp, Feishin and Symfonium mark the songs a
  // server streams; the words are in its tooltip and for screen readers.
  import type { Schemas } from "../api/client";
  import { curation } from "../curation.svelte";
  import { downloading } from "../downloading.svelte";
  import { provider } from "../format";
  import { offline } from "../offline.svelte";
  import Icon from "./Icon.svelte";
  import Ring from "./Ring.svelte";
  interface Props {
    /** The service it streams from; `null`/`undefined` is a file here, `"some"` is whichever service has
     * it, found when it first plays. */
    streamed: Schemas["ProviderId"] | "some" | null | undefined;
    /** The service that has it too, when a file here plays. */
    also?: Schemas["ProviderId"] | null | undefined;
    /** Also the service's name in words, where a row has room (the player, the song page). */
    named?: boolean;
    /** The song itself: says too when it is kept on this device, and plays without the server. */
    track?: string | undefined;
    /** The song, whichever release it is on: says when its file is on the way to the server, or just came. */
    song?: Schemas["RecordingUid"] | undefined;
    /** Of a play that is over: what sounded then, whatever the song plays from today. */
    then?: boolean;
  }
  const { streamed: said, also, named = false, track, song, then = false }: Props = $props();
  /** A list read before the file came says it streams. */
  const streamed = $derived(song !== undefined && downloading.came.has(song) ? null : said);
  const mark = $derived(song !== undefined && curation.adds && streamed !== null && streamed !== undefined ? downloading.mark(song) : undefined);
  const kept = $derived(track !== undefined && offline.has(track));
  /** It says so only of a file: a stream is one service. */
  const other = $derived(streamed === null || streamed === undefined ? also ?? undefined : undefined);
  const from = $derived(streamed === null || streamed === undefined ? `A file in your library${other === undefined ? "" : `. ${provider(other)} has it too`}` : streamed === "some" ? "Streams: chorus finds the service when you play it" : `Streams from ${provider(streamed)}`);
  const was = $derived(streamed === null || streamed === undefined || streamed === "some" ? "Played your file" : `Streamed from ${provider(streamed)}`);
  const what = $derived(then ? was : `${kept ? "Downloaded on this device. " : ""}${from}${mark === undefined ? "" : `. To the server: ${mark.says}`}`);
</script>

<span class="source" class:streamed={streamed !== null && streamed !== undefined} title={what} role="img" aria-label={what}>
  {#if mark?.kind === "going"}<Ring size={15} share={mark.share} />{:else if mark !== undefined}<Icon name="info" size={14} />{:else}<Icon name={streamed === null || streamed === undefined ? "disc" : "stream"} size={14} />{/if}{#if other !== undefined}<Icon name="stream" size={11} />{/if}{#if kept}<Icon name="kept" size={13} />{/if}
  {#if named}<span class="cut">{streamed === null || streamed === undefined ? "Your file" : streamed === "some" ? "Streams" : provider(streamed)}</span>{/if}
</span>

<style>
  .source {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    vertical-align: -2px;
    color: var(--ink-soft);
    font-size: 12px;
    font-weight: 600;
  }
  .streamed {
    color: var(--accent);
  }
</style>
