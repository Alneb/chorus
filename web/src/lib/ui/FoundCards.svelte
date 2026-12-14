<script lang="ts">
  // Albums or artists that aren't in the library: a click opens them in full.
  import type { Snippet } from "svelte";
  import type { FoundCard } from "../found";
  import { href } from "../router.svelte";
  import FoundOne from "./FoundOne.svelte";
  interface Props {
    title: string;
    note?: string;
    cards: readonly FoundCard[];
    /** One row that scrolls sideways instead of a grid. */
    row?: boolean;
    round?: boolean;
    /** What stands at the corner of the nth card. */
    corner?: Snippet<[number]>;
  }
  const { title, note = "", cards, row = false, round = false, corner }: Props = $props();
</script>

{#if cards.length > 0}
  <section>
    <h2>{title} {#if note !== ""}<small>{note}</small>{/if}</h2>
    <div class={row ? "shelf" : "grid"}>
      {#each cards as c, i (href(c.to))}
        <FoundOne card={c} {round} corner={corner === undefined ? undefined : at} />
        {#snippet at()}{@render corner?.(i)}{/snippet}
      {/each}
    </div>
  </section>
{/if}

<style>
  section {
    padding: 14px 0 10px;
  }
  h2 {
    padding: 0 28px;
    margin-bottom: 12px;
  }
  h2 small {
    margin-inline-start: 10px;
    font-weight: 450;
  }
  .shelf {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 158px;
    gap: 18px;
    overflow-x: auto;
    padding: 2px 28px 10px;
    scrollbar-width: none;
  }
  @media (max-width: 720px) {
    h2 {
      padding-inline: 18px;
    }
    .shelf {
      grid-auto-columns: 140px;
      gap: 12px;
      padding-inline: 18px;
    }
  }
</style>
