<script lang="ts" module>
  export type Column = "cover" | "artist" | "album" | "year" | "format";
</script>

<script lang="ts">
  // Songs in rows. Only the rows in sight exist, so a list of 10,000 scrolls like one of ten.
  import type { Snippet } from "svelte";
  import { learn, type Track } from "../data";
  import { clock, format } from "../format";
  import { player } from "../player";
  import { curation } from "../curation.svelte";
  import { ownable } from "../downloads";
  import { inApp } from "../app";
  import { keyAction, type Place, type Subject } from "../actions/model";
  import { all, NONE, pick, target, within, type Selection } from "../actions/selection";
  import { openMenu, runKey } from "./actions";
  import { drag } from "./drag.svelte";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  import Heart from "./Heart.svelte";
  import Icon from "./Icon.svelte";
  import { albumTo, artistTo, onLink, songTo } from "./links";
  import Source from "./Source.svelte";
  import To from "./To.svelte";

  interface Props {
    tracks: readonly Track[];
    columns?: readonly Column[];
    /** The album's own numbers instead of the place in this list. */
    numbered?: boolean;
    play: (index: number) => void;
    /** Near the end of the rows: load more. */
    more?: () => void;
    foot?: Snippet;
    /** Where these rows sit (a playlist, the queue…): what their menu adds. */
    place?: (rows: readonly number[]) => Place;
    /** The user's own order: rows can be dragged. `to` is the row it goes before (the length: the end). */
    move?: (from: number, to: number) => void;
    /** A row that is only the best guess: its “?” opens what else it could be. */
    doubt?: (index: number) => ((e: MouseEvent) => void) | undefined;
  }
  const { tracks, columns = ["cover", "album", "format"], numbered = false, play, more, foot, place = () => ({ in: "list" }), move, doubt }: Props = $props();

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

  /** Rows picked with Ctrl and Shift; the menu then acts on all of them (lib/actions/selection.ts). */
  let chosen: Selection = $state.raw(NONE);
  /** The row the arrow keys are on. */
  let active = $state(0);
  $effect(() => {
    chosen = within(chosen, tracks.length);
  });

  /** The songs of these rows as one subject; one row plays from there in its list. */
  function subject(rows: readonly number[]): Subject {
    const picked = rows.flatMap((i) => (tracks[i] === undefined ? [] : [tracks[i]]));
    const one = rows.length === 1 ? rows[0] : undefined;
    return { kind: "songs", tracks: picked, place: place(rows), ...(one === undefined ? {} : { start: () => { play(one); } }) };
  }

  /** The menu of a row, or of all picked rows when it is one of them. */
  function menuAt(e: MouseEvent, i: number): void {
    const t = target(chosen, i);
    chosen = t.selection;
    active = i;
    openMenu(e, subject(t.rows));
  }

  const mods = (e: MouseEvent | KeyboardEvent): { shift: boolean; toggle: boolean } => ({ shift: e.shiftKey, toggle: e.ctrlKey || e.metaKey });

  /** A click on the row's own buttons plays, unless Ctrl or Shift is held: then it picks. */
  function playOrPick(e: MouseEvent, i: number): void {
    if (e.shiftKey || e.ctrlKey || e.metaKey) return;
    e.stopPropagation();
    play(i);
  }

  /** A link in the row goes (links.ts). On a phone a tap plays, as every phone player does; Ctrl and
   *  Shift pick, with a mouse. */
  function rowClick(e: MouseEvent, i: number): void {
    if (onLink(e)) return;
    if (narrow && !e.shiftKey && !e.ctrlKey && !e.metaKey) {
      play(i);
      return;
    }
    chosen = pick(chosen, i, mods(e));
    active = i;
  }

  let table: HTMLElement | undefined = $state();
  const can = $derived({ curate: curation.allowed, ownable: false, link: !inApp });

  /** Arrows move, Shift+arrows pick, Enter plays, Delete takes out, Ctrl+A picks all, Escape lets go. */
  function keys(e: KeyboardEvent): void {
    // A key on one of the row's own buttons is that button's.
    if (!(e.target instanceof HTMLElement) || !e.target.matches("[role=option]")) return;
    const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10, Home: -Infinity, End: Infinity }[e.key];
    if (step !== undefined) {
      e.preventDefault();
      const to = Math.max(0, Math.min(tracks.length - 1, active + step));
      chosen = pick(chosen, to, { shift: e.shiftKey, toggle: false });
      focusRow(to);
      return;
    }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
      e.preventDefault();
      chosen = all(tracks.length);
      return;
    }
    if (e.key === "Escape" && chosen.picked.size > 0) {
      e.preventDefault();
      chosen = NONE;
      return;
    }
    const rows = chosen.picked.size > 0 ? [...chosen.picked].toSorted((a, b) => a - b) : [active];
    const s = subject(rows);
    const action = keyAction(e.key, s, { ...can, ownable: s.kind === "songs" && ownable(s.tracks).length > 0 });
    if (action !== undefined) runKey(action, s, e);
  }

  /** Bring the row into sight (it may not be drawn yet), then give it the focus. */
  function focusRow(i: number): void {
    active = i;
    const view = table?.closest("[data-view]");
    if (table === undefined || view === null || view === undefined) return;
    const top = table.getBoundingClientRect().top - view.getBoundingClientRect().top + view.scrollTop + i * height;
    if (top < view.scrollTop + 40) view.scrollTop = top - 40;
    else if (top + height > view.scrollTop + view.clientHeight) view.scrollTop = top + height - view.clientHeight;
    requestAnimationFrame(() => { table?.querySelector<HTMLElement>(`[data-row="${String(i)}"]`)?.focus({ preventScroll: true }); });
  }

  let dragged: number | undefined = $state();
  let over: number | undefined = $state();

  /** The gap nearest to the pointer. */
  function aim(e: DragEvent): void {
    if (dragged === undefined || table === undefined) return;
    e.preventDefault();
    over = Math.max(0, Math.min(tracks.length, Math.round((e.clientY - table.getBoundingClientRect().top) / height)));
  }

  function drop(e: DragEvent): void {
    if (dragged === undefined) return;
    e.preventDefault();
    if (over !== undefined && over !== dragged && over !== dragged + 1) move?.(dragged, over);
    dragged = over = undefined;
    drag.end();
  }

  /** Dragging a picked row takes all picked rows along (to a playlist or the queue); one row can also move here. */
  function dragStart(e: DragEvent, i: number): void {
    const t = target(chosen, i);
    chosen = t.selection;
    const s = subject(t.rows);
    if (s.kind === "songs") drag.start(e, s.tracks);
    dragged = move !== undefined && t.rows.length === 1 ? i : undefined;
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

{#snippet unsure(i: number)}
  {@const ask = doubt?.(i)}
  {#if ask !== undefined}<button type="button" class="doubt" tabindex="-1" title="This is the best guess. See what else it could be." aria-label="The best guess: see what else it could be" onclick={(e) => { e.stopPropagation(); ask(e); }}>?</button>{/if}
{/snippet}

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
  <div bind:this={table} class="rows" role="listbox" aria-label="Songs" aria-multiselectable="true" tabindex="-1" style:height="{tracks.length * height}px" ondragover={aim} ondrop={drop}>
    {#if over !== undefined}<i class="here" style:top="{over * height}px"></i>{/if}
    {#each tracks.slice(first, last) as t, k (first + k)}
      {@const i = first + k}
      {@const now = player.track?.id === t.id}
      <div
        class="row song-row"
        class:now
        class:picked={chosen.picked.has(i)}
        class:dragged={dragged === i}
        role="option"
        aria-selected={chosen.picked.has(i)}
        tabindex={i === active ? 0 : -1}
        data-row={i}
        draggable="true"
        ondragstart={(e) => { dragStart(e, i); }}
        ondragend={() => { dragged = over = undefined; drag.end(); }}
        style:top="{i * height}px"
        onclick={(e) => { rowClick(e, i); }}
        oncontextmenu={(e) => { menuAt(e, i); }}
        ondblclick={() => { play(i); }}
        onfocus={() => { active = i; }}
        onkeydown={keys}
      >
        {#if !narrow || !has("cover")}
          <button type="button" class="no" tabindex="-1" aria-label="Play {t.title}" onclick={(e) => { playOrPick(e, i); }}>
            {#if now}
              <span class="sign" class:still={!player.playing}><i></i><i></i><i></i></span>
            {:else}
              <span class="n figures">{numbered ? (t.number ?? i + 1) : i + 1}</span>
            {/if}
            <span class="p"><Icon name="play" fill size={15} /></span>
          </button>
        {/if}
        {#if has("cover")}
          <button type="button" tabindex="-1" aria-label="Play {t.title}" onclick={(e) => { playOrPick(e, i); }}>
            <Cover url={t.cover_url} name={t.album} size={40} />
          </button>
        {/if}
        <span class="names">
          <span class="first">
            <To to={songTo(t.recording)} cut><b class="title">{t.title}</b><Latin text={t.title} /></To>
            {#if !has("format")}<Source streamed={t.streamed} />{/if}
          </span>
          {#if has("artist") || has("cover")}
            <small class="cut">
              <To to={artistTo(t.artist_id)}>{t.artist}<Latin text={t.artist} /></To>{@render unsure(i)}
            </small>
          {/if}
        </span>
        {#if has("album")}
          <span class="soft cut"><To to={albumTo(t.album_id)}>{t.album}</To></span>
        {/if}
        {#if has("year")}<span class="soft end figures">{t.year ?? ""}</span>{/if}
        {#if has("format")}
          <span class="soft format"><Source streamed={t.streamed} /><span class="cut">{format(t)}</span></span>
        {/if}
        <Heart of={{ kind: "recording", id: t.recording }} title={t.title} />
        {#if !narrow}<span class="end figures">{clock(t.duration_ms)}</span>{/if}
        <button type="button" class="round dots" aria-label="More about {t.title}" tabindex="-1" onclick={(e) => { menuAt(e, i); }}>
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
  .row:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .picked,
  .picked:hover {
    background: color-mix(in oklab, var(--accent) 16%, transparent);
  }
  .doubt {
    width: 18px;
    height: 18px;
    margin-inline-start: 4px;
    border-radius: 50%;
    background: var(--hover);
    font-weight: 700;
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
  .names {
    display: grid;
    min-width: 0;
  }
  .first {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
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
