<script lang="ts">
  // The top of a page about one thing: its picture, name, facts and buttons. The buttons in one order
  // on every such page (owner, 2026-12-14, item 4; Spotify's and Feishin's album and artist headers):
  // `acts` holds what is done with it (Play, Shuffle, then its heart and keep-here, its "···" last);
  // `views` how it is shown (only yours, sort), apart on the right. All are icons, Play round and big (owner,
  // 2026-12-16; Spotify's): the words are for screen readers. A phone has them in one row, Play at its end.
  import type { Snippet } from "svelte";
  import Latin from "./Latin.svelte";
  import { pageName } from "./pageName.svelte";
  import { tint } from "./tint.svelte";
  interface Props {
    title: string;
    /** The cover whose colour the top of the page takes a little of. */
    cover?: string | null | undefined;
    picture?: Snippet | undefined;
    children?: Snippet;
    acts?: Snippet;
    views?: Snippet;
  }
  const { title, cover, picture, children, acts, views }: Props = $props();
</script>

<header class:bare={picture === undefined} class:tinted={cover !== undefined} {@attach cover !== undefined && tint(() => cover)}>
  {#if picture !== undefined}<div class="picture">{@render picture()}</div>{/if}
  <div class="text">
    <h1 {@attach pageName.is(title)} class:long={title.length > 26}>{title}<Latin text={title} line /></h1>
    {@render children?.()}
    {#if acts !== undefined || views !== undefined}
      <div class="acts">
        {@render acts?.()}
        {#if views !== undefined}<div class="views">{@render views()}</div>{/if}
      </div>
    {/if}
  </div>
</header>

<style>
  header {
    display: grid;
    grid-template-columns: clamp(140px, 22%, 216px) 1fr;
    gap: 26px;
    align-items: end;
    padding: 28px 28px 20px;
  }
  .tinted {
    margin-bottom: 10px;
    background: var(--panel);
  }
  header:not(.bare) h1 {
    font-size: clamp(34px, 4vw, 60px);
  }
  .bare {
    grid-template-columns: 1fr;
    padding-bottom: 14px;
  }
  .text {
    display: grid;
    gap: 7px;
  }
  header:not(.bare) .long,
  .long {
    font-size: clamp(28px, 3.2vw, 44px);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-top: 9px;
  }
  header:not(.bare) .acts {
    gap: 6px;
  }
  header:not(.bare) .acts :global(:is(.go, .quiet)) {
    justify-content: center;
    flex: none;
    gap: 0;
    width: 44px;
    height: 44px;
    min-height: 0;
    padding: 0;
    border-radius: 50%;
    font-size: 0;
  }
  header:not(.bare) .acts :global(.go) {
    width: 58px;
    height: 58px;
    margin-inline-end: 10px;
  }
  header:not(.bare) .acts :global(.quiet) {
    background: none;
    color: var(--ink-soft);
  }
  header:not(.bare) .acts :global(:is(.quiet, .round):hover) {
    color: var(--ink);
  }
  header:not(.bare) .acts :global(.quiet[aria-pressed="true"]) {
    color: var(--accent);
  }
  .views {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    min-width: 0;
    margin-inline-start: auto;
  }
  @media (max-width: 720px) {
    header {
      grid-template-columns: 1fr;
      padding: 20px 18px 14px;
    }
    .picture {
      --cover-radius: 22px;
    }
    /* An artist's portrait and a playlist's covers leave room for the songs below; an album's cover is the page. */
    .picture:has(:global(.circle)) {
      width: 46vw;
    }
    .picture:has(:global(.covers)) {
      width: 58vw;
    }
    h1,
    .long {
      font-size: 32px;
    }
    header:not(.bare) .acts {
      flex-wrap: nowrap;
      gap: 0;
      margin-inline-start: -10px;
    }
    /* What stands before it is at the left, Shuffle and Play at the right. */
    header:not(.bare) .acts::before {
      content: "";
      flex: 1;
      order: 2;
    }
    header:not(.bare) .views {
      order: 1;
      flex-wrap: nowrap;
      gap: 0;
      margin: 0;
    }
    /* No room for its words beside Play. */
    header:not(.bare) .views :global(.sort span) {
      display: none;
    }
    header:not(.bare) .views :global(.sort) {
      border: 0;
      padding: 0 10px;
    }
    header:not(.bare) .acts :global(.quiet) {
      order: 3;
    }
    header:not(.bare) .acts :global(.go) {
      order: 4;
      width: 54px;
      height: 54px;
      margin-inline: 6px 0;
    }
  }
</style>
