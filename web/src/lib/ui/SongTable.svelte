<script lang="ts" module>
  export type Column = "cover" | "artist" | "album" | "year" | "format";
</script>

<script lang="ts">
  // Songs in rows. Only the rows in sight exist, so a list of 10,000 scrolls like one of ten.
  import type { Snippet } from "svelte";
  import { learn, type Track } from "../data";
  import { clock, format, streams } from "../format";
  import { player } from "../player";
  import { href } from "../router.svelte";
  import { songMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  import Heart from "./Heart.svelte";
  import Icon from "./Icon.svelte";
  import type { Item } from "./menu.svelte";

  interface Props {
    tracks: readonly Track[];
    columns?: readonly Column[];
    /** The album's own numbers instead of the place in this list. */
    numbered?: boolean;
    play: (index: number) => void;
    /** Near the end of the rows: load more. */
    more?: () => void;
    foot?: Snippet;
    /** What this list adds to a song's menu. */
    extra?: (index: number) => Item[];
    /** The user's own order: rows can be dragged. `to` is the row it goes before (the length: the end). */
    move?: (from: number, to: number) => void;
  }
  const { tracks, columns = ["cover", "album", "format"], numbered = false, play, more, foot, extra, move }: Props = $props();

  let table: HTMLElement | undefined = $state();
  let width = $state(0);
  let first = $state(0);
  let last = $state(40);
  const narrow = $derived(width > 0 && width < 560);
  const height = $derived(narrow ? 56 : columns.includes("cover") ? 52 : 44);
  const shown = $derived(narrow ? columns.filter((c) => c === "cover") : width < 760 ? columns.filter((c) => c !== "year") : columns);
  const has = (c: Column): boolean => shown.includes(c);
  const template = $derived(
    [
      narrow && has("cover") ? "" : "36px",
      has("cover") ? "40px" : "",
      "minmax(0, 2.4fr)",
      has("album") ? "minmax(0, 1.6fr)" : "",
      has("year") ? "52px" : "",
      has("format") ? "92px" : "",
      "40px",
      narrow ? "" : "52px",
      "40px",
    ].join(" "),
  );

  const items = (i: number): Item[] => extra?.(i) ?? [];

  let dragged: number | undefined = $state();
  let over: number | undefined = $state();

  /** The gap nearest to the pointer. */
  function aim(e: DragEvent): void {
    if (dragged === undefined || table === undefined) return;
    e.preventDefault();
    over = Math.max(0, Math.min(tracks.length, Math.round((e.clientY - table.getBoundingClientRect().top) / height)));
  }

  function drop(e: DragEvent): void {
    e.preventDefault();
    if (dragged !== undefined && over !== undefined && over !== dragged && over !== dragged + 1) move?.(dragged, over);
    dragged = over = undefined;
  }

  $effect(() => {
    learn(tracks);
  });

  $effect(() => {
    const el = table;
    const view = el?.closest("[data-view]");
    if (el === undefined || view === null || view === undefined) return;
    const total = tracks.length;
    const look = (): void => {
      const above = view.getBoundingClientRect().top - el.getBoundingClientRect().top;
      first = Math.max(0, Math.floor(above / height) - 8);
      last = Math.min(total, Math.ceil((above + view.clientHeight) / height) + 8);
      if (last >= total - 20) more?.();
    };
    look();
    view.addEventListener("scroll", look, { passive: true });
    const size = new ResizeObserver(look);
    size.observe(view);
    return () => {
      view.removeEventListener("scroll", look);
      size.disconnect();
    };
  });
</script>

<div class="songs" class:narrow bind:clientWidth={width} style:--cols={template} style:--row="{height}px">
  {#if !narrow}
    <div class="head" aria-hidden="true">
      <span class="no">#</span>
      {#if has("cover")}<span></span>{/if}
      <span>Song</span>
      {#if has("album")}<span>Album</span>{/if}
      {#if has("year")}<span class="end">Year</span>{/if}
      {#if has("format")}<span>Format</span>{/if}
      <span></span>
      <span class="end">Length</span>
      <span></span>
    </div>
  {/if}
  <div bind:this={table} class="rows" role="list" style:height="{tracks.length * height}px" ondragover={aim} ondrop={drop}>
    {#if over !== undefined}<i class="here" style:top="{over * height}px"></i>{/if}
    {#each tracks.slice(first, last) as t, k (first + k)}
      {@const i = first + k}
      {@const now = player.track?.id === t.id}
      <div
        class="row song"
        class:now
        class:dragged={dragged === i}
        role="listitem"
        draggable={move !== undefined}
        ondragstart={(e) => {
          dragged = i;
          e.dataTransfer?.setData("text/plain", t.title);
        }}
        ondragend={() => { dragged = over = undefined; }}
        style:top="{i * height}px"
        oncontextmenu={(e) => { songMenu(e, [t], items(i)); }}
        ondblclick={() => { play(i); }}
      >
        {#if !narrow || !has("cover")}
          <button type="button" class="no" aria-label="Play {t.title}" onclick={() => { play(i); }}>
            {#if now}
              <span class="sign" class:still={!player.playing}><i></i><i></i><i></i></span>
            {:else}
              <span class="n figures">{numbered ? (t.number ?? i + 1) : i + 1}</span>
            {/if}
            <span class="p"><Icon name="play" fill size={15} /></span>
          </button>
        {/if}
        {#if has("cover")}
          <button type="button" tabindex="-1" aria-label="Play {t.title}" onclick={() => { play(i); }}>
            <Cover url={t.cover_url} name={t.album} size={40} />
          </button>
        {/if}
        <span>
          <button type="button" class="title cut" onclick={() => { play(i); }}>{t.title}<Latin text={t.title} /></button>
          {#if has("artist") || has("cover")}
            <small class="cut">
              {#if t.artist_id === null || t.artist_id === undefined}{t.artist}{:else}<a
                  href={href({ page: "artist", id: t.artist_id })}>{t.artist}<Latin text={t.artist} /></a
                >{/if}
            </small>
          {/if}
        </span>
        {#if has("album")}
          <a class="soft cut" href={href({ page: "album", id: t.album_id })}>{t.album}</a>
        {/if}
        {#if has("year")}<span class="soft end figures">{t.year ?? ""}</span>{/if}
        {#if has("format")}
          {@const from = streams(t)}
          <span class="soft format" title={from === undefined ? undefined : `Streams from ${from}`}><span class="cut">{format(t)}</span>{#if from !== undefined}<Icon name="stream" size={14} />{/if}</span>
        {/if}
        <Heart of={{ kind: "recording", id: t.recording }} title={t.title} />
        {#if !narrow}<span class="end figures">{clock(t.duration_ms)}</span>{/if}
        <button type="button" class="round dots" aria-label="More about {t.title}" onclick={(e) => { songMenu(e, [t], items(i)); }}>
          <Icon name="more" />
        </button>
      </div>
    {/each}
  </div>
  {@render foot?.()}
</div>

<style>
  .songs {
    padding: 0 18px 24px;
  }
  .head,
  .row {
    display: grid;
    grid-template-columns: var(--cols);
    gap: 14px;
    align-items: center;
    padding: 0 10px;
  }
  .head {
    position: sticky;
    top: 0;
    z-index: 2;
    height: 38px;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  .rows {
    position: relative;
  }
  .row {
    position: absolute;
    inset-inline: 0;
    height: var(--row);
    border-radius: var(--radius-control);
  }
  .dragged {
    opacity: 0.4;
  }
  .here {
    position: absolute;
    z-index: 1;
    inset-inline: 10px;
    height: 3px;
    border-radius: 2px;
    background: var(--accent);
    translate: 0 -50%;
    pointer-events: none;
  }
  a:hover {
    text-decoration: underline;
  }
  .soft {
    color: var(--ink-soft);
  }
  .format {
    display: flex;
    gap: 5px;
    align-items: center;
    min-width: 0;
  }
  .end {
    text-align: end;
  }
  .no {
    display: grid;
    place-items: center;
    height: 100%;
    color: var(--ink-soft);
  }
  .p,
  .row:hover .n,
  .row:hover .sign {
    display: none;
  }
  .row:hover .p {
    display: block;
    color: var(--ink);
  }
  .sign {
    display: flex;
    gap: 2px;
    align-items: end;
    height: 14px;
    color: var(--accent);
  }
  .sign i {
    width: 3px;
    height: 100%;
    background: currentColor;
    transform-origin: bottom;
    animation: beat 0.9s ease-in-out infinite alternate;
  }
  .sign i:nth-child(1) {
    animation-delay: -0.5s;
  }
  .sign i:nth-child(3) {
    animation-delay: -0.25s;
  }
  .still i {
    animation-play-state: paused;
  }
  @keyframes beat {
    from {
      transform: scaleY(0.3);
    }
  }
  .narrow {
    padding-inline: 8px;
  }
  .narrow .row {
    gap: 10px;
    padding-inline: 8px 0;
  }
</style>
