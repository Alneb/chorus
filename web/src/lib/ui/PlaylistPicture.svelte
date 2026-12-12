<script lang="ts">
  // A playlist's covers, read when it comes into sight.
  import type { Schemas } from "../api/client";
  import { playlist, type Track } from "../data";
  import Quad from "./Quad.svelte";
  const { id, name, size }: { id: Schemas["PlaylistUid"]; name: string; size: number } = $props();
  let tracks: Track[] = $state.raw([]);
  let place: HTMLElement | undefined = $state();

  $effect(() => {
    const el = place;
    if (el === undefined) return;
    const of = id;
    const seen = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      seen.disconnect();
      playlist(of).then(
        (p) => {
          if (of === id) tracks = p.entries.slice(0, 40).flatMap((e) => (e.track ? [e.track] : []));
        },
        () => undefined,
      );
    });
    seen.observe(el);
    return () => {
      seen.disconnect();
    };
  });
</script>

<span bind:this={place}><Quad {tracks} {name} {size} /></span>

<style>
  span {
    display: block;
  }
</style>
