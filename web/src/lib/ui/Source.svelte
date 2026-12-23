<script lang="ts">
  // Where a song plays from (owner, 2026-12-14, item 5): a file of the library, or a streaming service
  // and which one: a disc or the stream mark, as the format cell first drew them. One mark on every song row, as Plexamp, Feishin and Symfonium mark the songs a
  // server streams; the words are in its tooltip and for screen readers.
  import type { Schemas } from "../api/client";
  import { provider } from "../format";
  import { offline } from "../offline.svelte";
  import Icon from "./Icon.svelte";
  interface Props {
    /** The service it streams from; `null`/`undefined` is a file here, `"some"` is whichever service has
     * it, found when it first plays. */
    streamed: Schemas["ProviderId"] | "some" | null | undefined;
    /** Also the service's name in words, where a row has room (the player, the song page). */
    named?: boolean;
    /** The song itself: says too when it is kept on this device, and plays without the server. */
    track?: string | undefined;
    /** Of a play that is over: what sounded then, whatever the song plays from today. */
    then?: boolean;
  }
  const { streamed, named = false, track, then = false }: Props = $props();
  const kept = $derived(track !== undefined && offline.has(track));
  const from = $derived(streamed === null || streamed === undefined ? "A file in your library" : streamed === "some" ? "Streams: chorus finds the service when you play it" : `Streams from ${provider(streamed)}`);
  const was = $derived(streamed === null || streamed === undefined || streamed === "some" ? "Played your file" : `Streamed from ${provider(streamed)}`);
  const what = $derived(then ? was : kept ? `Downloaded on this device. ${from}` : from);
</script>

<span class="source" class:streamed={streamed !== null && streamed !== undefined} title={what} role="img" aria-label={what}>
  <Icon name={streamed === null || streamed === undefined ? "disc" : "stream"} size={14} />{#if kept}<Icon name="kept" size={13} />{/if}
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
