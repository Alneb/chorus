<script lang="ts">
  // A cover, or a plain square with the album's first letter where there is none.
  import { mediaUrl } from "../app";
  import { sized } from "../data";
  const {
    url,
    name,
    size,
    round = false,
  }: { url: string | null | undefined; name: string; size: number; round?: boolean } = $props();
  let broken: string | undefined = $state();
  const src = $derived(url === null || url === undefined || url === broken ? undefined : mediaUrl(sized(url, size)));
</script>

<span class="cover" class:round>
  {#if src === undefined}
    <span class="letter" aria-hidden="true" style:--size="{size}px">{name.trim().charAt(0).toUpperCase()}</span>
  {:else}
    <img {src} alt="" loading="lazy" decoding="async" onerror={() => (broken = url ?? undefined)} />
  {/if}
</span>

<style>
  .cover {
    display: block;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    border-radius: var(--cover-radius, var(--radius-cover));
    background: color-mix(in oklab, var(--ink) 10%, var(--panel));
  }
  .round {
    border-radius: 50%;
  }
  img {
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
