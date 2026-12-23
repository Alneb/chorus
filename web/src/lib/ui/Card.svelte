<script lang="ts">
  // An album, an artist or a playlist in a grid or on a shelf: the whole card opens it, a mouse finds
  // Play and "…" on it, and a right click or a long press gives the same menu.
  import type { Snippet } from "svelte";
  import type { Subject } from "../actions/model";
  import { href, type Route } from "../router.svelte";
  import { openMenu, run } from "./actions";
  import Icon from "./Icon.svelte";
  import Latin from "./Latin.svelte";

  interface Props {
    of: Exclude<Subject, { kind: "songs" | "listen" }>;
    name: string;
    to: Route;
    picture: Snippet;
    /** The line under the name. */
    children: Snippet;
    /** A round picture with its words in the middle: an artist. */
    round?: boolean;
    /** Nothing in it plays. */
    empty?: boolean;
  }
  const { of, name, to, picture, children, round = false, empty = false }: Props = $props();
  const more = (e: MouseEvent): void => { openMenu(e, of); };
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="card" class:round-card={round} oncontextmenu={more}>
  <div class="pic">
    <a href={href(to)} tabindex="-1" aria-hidden="true">{@render picture()}</a>
    {#if !empty}<button type="button" class="play" aria-label="Play {name}" onclick={(e) => { run("play", of, e, undefined); }}>
      <Icon name="play" fill />
    </button>{/if}
  </div>
  <span class="name">
    <a href={href(to)}><b class="cut">{name}<Latin text={name} /></b></a>
    <button type="button" class="round dots" aria-label="More about {name}" onclick={more}><Icon name="more" size={18} /></button>
  </span>
  <small class="cut">{@render children()}</small>
</div>

<style>
  .card {
    position: relative;
    min-width: 0;
  }
  .name a::after {
    content: "";
    position: absolute;
    inset: 0;
  }
  .play,
  .dots {
    z-index: 1;
  }
  /* The artist's name goes to the artist, above the card's own link. */
  small :global(a) {
    position: relative;
    z-index: 1;
  }
  .pic {
    position: relative;
    margin-bottom: 9px;
  }
  .play {
    position: absolute;
    inset: auto 8px 8px auto;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    background: var(--fill);
    color: var(--on-fill);
    opacity: 0;
    transition: opacity 0.12s;
  }
  .card:hover .play,
  .play:focus-visible {
    opacity: 1;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .name a {
    flex: 1;
    min-width: 0;
  }
  .dots {
    flex: none;
    width: 28px;
    height: 28px;
    /* The name's line stays as high as on a card without it (FoundOne). */
    margin-block: -4px;
    opacity: 0;
  }
  .card:hover .dots,
  .dots:focus-visible {
    opacity: 1;
  }
  .round-card {
    text-align: center;
  }
  /* The name stays in the middle, with as much room on its other side as "…" takes. */
  .round-card .name {
    position: relative;
  }
  .round-card .dots {
    position: absolute;
    inset-inline-end: 0;
  }
  @media (hover: hover) {
    .round-card:hover .name,
    .round-card .name:has(.dots:focus-visible) {
      padding-inline: 28px;
    }
  }
  /* A touch screen opens the menu with a long press (the right click of touch). */
  @media (hover: none) {
    .dots,
    .play {
      display: none;
    }
  }
</style>
