<script lang="ts">
  // Keeps the server's stream board polled while a streamed song loads (the waiting words read it).
  import { player } from "../player";
  import { streaming } from "../streaming.svelte";
  const id = $derived(player.track?.id);
  const streamed = $derived(player.track?.streamed !== null && player.track?.streamed !== undefined);
  const waiting = $derived(player.waiting);
  const playing = $derived(player.playing);

  $effect(() => {
    streaming.follow(id);
  });

  $effect(() => {
    const track = id;
    if (track === undefined || !streamed || !waiting) return;
    const ask = async (): Promise<void> => {
      await streaming.look(track);
    };
    void ask();
    const timer = setInterval(() => { void ask(); }, 400);
    return () => { clearInterval(timer); };
  });

  $effect(() => {
    if (playing && !waiting) streaming.clear(id);
  });
</script>
