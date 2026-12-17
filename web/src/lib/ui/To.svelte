<script lang="ts">
  // A name that goes to its page (links.ts), or plain words when there is none. A real <a>: it
  // opens in a new tab, a long press offers its menu on a phone, and the router keeps it in the page.
  import type { Snippet } from "svelte";
  import { guestLink } from "../guest";
  import { href, type Route } from "../router.svelte";
  import { standing } from "../standing.svelte";
  interface Props {
    to: Route | undefined;
    children: Snippet;
    /** One line, cut with "…". */
    cut?: boolean;
    title?: string;
    /** The artist's name, when it names one: a guest's way to their page. */
    artist?: string | undefined;
  }
  const { to: page, children, cut = false, title, artist }: Props = $props();
  const to = $derived(standing.guest ? guestLink(page, artist) : page);
</script>

{#if to === undefined}<span class:cut {title}>{@render children()}</span>{:else}<a class="to" class:cut href={href(to)} {title} draggable="false">{@render children()}</a>{/if}

<style>
  .to {
    color: inherit;
    text-decoration: none;
  }
  .to:focus-visible {
    text-decoration: underline;
  }
  /* A finger leaves its hover behind on what it touched. */
  @media (hover: hover) {
    .to:hover {
      text-decoration: underline;
    }
  }
  /* A finger needs more than the letters' height; the row around keeps its own size. */
  @media (pointer: coarse) {
    .to {
      padding-block: 6px;
      margin-block: -6px;
    }
  }
</style>
