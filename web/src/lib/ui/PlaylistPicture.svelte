<script lang="ts">
  // A playlist's picture. The server makes it and the list names it; where nobody signed its address
  // (the app without its server) it is put together here from the songs, read when it comes into sight.
  import type { Schemas } from "../api/client";
  import { playlist, type Track } from "../data";
  import Cover from "./Cover.svelte";
  import Quad from "./Quad.svelte";
  type Playlist = Schemas["PlaylistDto"];
  const { of, name, size }: { of: Pick<Playlist, "id"> & Partial<Playlist>; name: string; size: number } = $props();
  const made = $derived(of.cover_url?.includes("sig=") === true ? of.cover_url : undefined);
  let tracks: Track[] = $state.raw([]);
  let place: HTMLElement | undefined = $state();

  $effect(() => {
    const el = place;
    if (el === undefined || made !== undefined || of.entries === 0) return;
    const { id } = of;
    const seen = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      seen.disconnect();
      playlist(id).then(
        (p) => {
          if (of.id === id) tracks = p.entries.slice(0, 40).flatMap((e) => (e.track ? [e.track] : []));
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

<span bind:this={place}>{#if made !== undefined}<Cover url={made} {name} {size} />{:else}<Quad {tracks} {name} {size} />{/if}</span>

<style>
  span {
    display: block;
  }
</style>
