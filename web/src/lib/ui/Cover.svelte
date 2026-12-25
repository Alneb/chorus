<script lang="ts">
  // A cover, or a plain square with the album's first letter where there is none.
  import { mediaUrl } from "../app";
  import { sized } from "../data";
  import { initial } from "../format";
  import { live } from "../live.svelte";
  import { comesLater, isNone } from "../noPicture";
  import { pictureOf } from "../view";
  const {
    url,
    name,
    size,
    round = false,
  }: { url: string | null | undefined; name: string; size: number; round?: boolean } = $props();
  /** The picture that didn't come. One there isn't is left to noPicture.ts. Else it may only be late (its
      archive is busy) or the server away: asked again with growing waits, and once more when the server
      is back. */
  const AGAIN = [1000, 4000, 15_000, 60_000, 300_000];
  let broken: string | undefined = $state();
  let failures = 0;
  /** Goes up when the picture is another one, so an answer about the last one changes nothing. */
  let turn = 0;
  let again: ReturnType<typeof setTimeout> | undefined;
  async function fail(): Promise<void> {
    const [mine, asked] = [turn, src];
    broken = url ?? undefined;
    kept = undefined;
    if (asked !== undefined && url?.startsWith("/") === true && await isNone(asked)) {
      if (failures++ === 0 && await comesLater(asked) && mine === turn) broken = undefined;
      return;
    }
    const wait = AGAIN[failures++];
    if (wait !== undefined && mine === turn) again = setTimeout(() => (broken = undefined), wait);
  }
  $effect(() => {
    void url;
    if (live.connected) {
      failures = 0;
      broken = undefined;
    }
    return () => {
      turn++;
      clearTimeout(again);
    };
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
    <span class="letter" aria-hidden="true">{initial(name)}</span>
  {:else}
    <img {src} alt="" loading="lazy" decoding="async" onerror={() => void fail()} />
  {/if}
</span>

<style>
  .cover {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    container-type: inline-size;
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
  /* Its size follows the box, which is often smaller than the picture asked for. */
  .letter {
    display: grid;
    place-items: center;
    height: 100%;
    color: var(--ink-soft);
    font: var(--weight-title) 42cqw / 1 var(--font-title);
  }
</style>
