<script lang="ts">
  // What a song is doing while it loads: a provider lookup, its bytes and share, buffering %, or why it
  // failed. It takes the place of the line it is given, so what stands around it never moves.
  import type { Snippet } from "svelte";
  import { provider } from "../format";
  import { player } from "../player";
  import { streaming } from "../streaming.svelte";
  import { streamLine } from "../streamProgress";
  const { children }: { children: Snippet } = $props();
  const track = $derived(player.track);
  const activity = $derived(streaming.of(track?.id));
  const name = $derived(track?.streamed !== null && track?.streamed !== undefined ? provider(track.streamed) : undefined);
  const line = $derived(streamLine({ activity, playing: player.playing, waiting: player.waiting, streamed: name !== undefined, provider: name, buffered: player.buffered }));
</script>

{#if line !== undefined}<span role="status" title={line}>{line}</span>{:else}{@render children()}{/if}
