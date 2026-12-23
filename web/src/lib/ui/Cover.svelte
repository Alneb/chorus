<script lang="ts">
  // A cover, or a plain square with the album's first letter where there is none.
  import { mediaUrl } from "../app";
  import { sized } from "../data";
  import { live } from "../live.svelte";
  import { pictureOf } from "../view";
  const {
    url,
    name,
    size,
    round = false,
  }: { url: string | null | undefined; name: string; size: number; round?: boolean } = $props();
  /** The picture that didn't come. It may only be late (its archive is busy) or the server away: asked
      again with growing waits, and once more when the server is back. A picture nobody has is answered
      from the browser's own cache. */
  const AGAIN = [1000, 4000, 15_000];
  let broken: string | undefined = $state();
  let failures = 0;
  function fail(): void {
    broken = url ?? undefined;
    kept = undefined;
    const wait = AGAIN[failures++];
    if (wait !== undefined) again = setTimeout(() => (broken = undefined), wait);
  }
  let again: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    void url;
    if (live.connected) {
      failures = 0;
      broken = undefined;
    }
    return () => { clearTimeout(again); };
  });
  /** What is drawn now. The same picture under another signature (a page drawn from what is kept here,
      then from the server's answer) stays as it is: a new address made every cover on it blink. */
  let kept: { picture: string; src: string } | undefined;
  const src = $derived.by(() => {
    if (url === null || url === undefined || url === broken) return undefined;
    const wanted = sized(url, size);
    const picture = pictureOf(wanted);
    if (kept?.picture !== picture) kept = { picture, src: mediaUrl(wanted) };
    return kept.src;
  });
</script>

<span class="cover" class:circle={round}>
  {#if src === undefined}
    <span class="letter" aria-hidden="true" style:--size="{size}px">{name.trim().charAt(0).toUpperCase()}</span>
  {:else}
    <img {src} alt="" loading="lazy" decoding="async" onerror={fail} />
  {/if}
</span>

<style>
  .cover {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    border-radius: var(--cover-radius, var(--radius-cover));
    background: color-mix(in oklab, var(--ink) 10%, var(--panel));
  }
  /* Not `.round`: that global class is the 40 px round button (base.css). */
  .circle {
    border-radius: 50%;
  }
  /* Out of the flow, so a picture that isn't square (YouTube's wide artist banners) never sets
     the box's height: the box stays square and the picture is cropped to it. */
  img {
    position: absolute;
    inset: 0;
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .letter {
    display: grid;
    place-items: center;
    height: 100%;
    color: var(--ink-soft);
    font: var(--weight-title) calc(var(--size) * 0.42) / 1 var(--font-title);
  }
</style>
