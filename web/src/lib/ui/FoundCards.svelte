<script lang="ts" module>
  import type { Route } from "../router.svelte";
  export interface FoundCard {
    to: Route;
    title: string;
    note: string;
    cover: string | null | undefined;
  }
</script>

<script lang="ts">
  // Albums or artists that aren't in the library: a click opens them in full.
  import type { Snippet } from "svelte";
  import { href } from "../router.svelte";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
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
        <div class="card">
          <a href={href(c.to)}><Cover url={c.cover} name={c.title} size={180} {round} /><b class="cut">{c.title}<Latin text={c.title} /></b></a>
          <small class="cut" title={c.note}>{c.note}</small>
          {@render corner?.(i)}
        </div>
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
  b {
    margin-top: 9px;
  }
  .card {
    position: relative;
    min-width: 0;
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
