<script lang="ts">
  // What a song is doing while it loads: a provider lookup, its bytes and share, buffering %, or why it failed.
  import { provider } from "../format";
  import { player } from "../player";
  import { streaming } from "../streaming.svelte";
  import { streamLine } from "../streamProgress";
  const track = $derived(player.track);
  const activity = $derived(streaming.of(track?.id));
  const name = $derived(track?.streamed !== null && track?.streamed !== undefined ? provider(track.streamed) : undefined);
  const line = $derived(streamLine({ activity, playing: player.playing, waiting: player.waiting, streamed: name !== undefined, provider: name, buffered: player.buffered }));
</script>

{#if line !== undefined}<span class="stream-notice" role="status">{line}</span>{/if}

<style>
  .stream-notice {
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
</style>
