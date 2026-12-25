<script lang="ts">
  // Songs in rows. Only the rows in sight exist, so a list of 10,000 scrolls like one of ten.
  import type { Snippet } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import { isNarrow, shownIn, template as columnsFor, type Column } from "./columns";
  import { learn, type Track } from "../data";
  import { formatFrom } from "../format";
  import { player } from "../player";
  import { playingRows } from "../player/playingRow";
  import { clip } from "../clip.svelte";
  import { live } from "../live.svelte";
  import { offline } from "../offline.svelte";
  import { actionsFor, keyAction, type Place, type Subject } from "../actions/model";
  import { all, movedTo, NONE, pick, target, within, type Selection } from "../actions/selection";
  import { can, openMenu, runHere } from "./actions";
  import DiscHead from "./DiscHead.svelte";
  import { drag } from "./drag.svelte";
  import { isGap, type Gap } from "./gap";
  import Icon from "./Icon.svelte";
  import { InSight } from "./inSight.svelte";
  import { onLink } from "./links";
  import PickedBar from "./PickedBar.svelte";
  import { Reorder } from "./reorder.svelte";
  import SongCells from "./SongCells.svelte";
  import SongHead from "./SongHead.svelte";
  import { swipe } from "./swipe";

  interface Props {
    tracks: readonly (Track | Gap)[];
    columns?: readonly Column[];
    /** The album's own numbers instead of the place in this list. */
    numbered?: boolean;
    play: (index: number) => void;
    /** The rows an album's discs begin at (lib/discs.ts), and what plays one of them. */
    discs?: ReadonlyMap<number, number>;
    playDisc?: (disc: number) => void;
    /** Near the end of the rows: load more. */
    more?: () => void;
    foot?: Snippet;
    /** The list goes on under it with rows of another kind: each row says its own format, and no room is left. */
    goesOn?: boolean;
    /** Where these rows sit (a playlist, the queue…): what their menu adds. */
    place?: (rows: readonly number[]) => Place;
    /** The user's own order: rows can be dragged. `to` is the row they go before (the length: the end). */
    move?: (rows: readonly number[], to: number) => void;
    /** Songs from another list are let go before row `to`. */
    insert?: (tracks: readonly Track[], to: number) => void;
    /** A row that is only the best guess: its “Guess” opens what else it could be. */
    doubt?: (index: number) => ((e: MouseEvent) => void) | undefined;
  }
  const { tracks, columns = ["cover", "album", "format"], numbered = false, play, discs, playDisc, more, foot, goesOn = false, place = () => ({ in: "list" }), move, insert, doubt }: Props = $props();

  const songs = $derived(tracks.filter((t): t is Track => !isGap(t)));
  function start(i: number): void {
    const t = tracks[i];
    if (t !== undefined && isGap(t)) t.play();
    else play(i);
  }

  let width = $state(0);
  const mouse = new MediaQuery("pointer: fine");
  const narrow = $derived(isNarrow(width));
  const height = $derived(narrow ? 56 : columns.includes("cover") ? 52 : 44);
  /** How tall the heading of a disc is. */
  const HEAD = 48;
  const heads = $derived([...(discs ?? [])]);
  /** Where a row stands, below the headings before it. */
  const topOf = (i: number): number => i * height + heads.filter(([at]) => at <= i).length * HEAD;
  const shown = $derived(shownIn(width, columns));
  const playing = $derived(playingRows<string>(tracks, player.track?.id, player.played.at(-1)?.track, player.following[0]?.track));
  /** The format every song here has: said once, at the head, instead of on each row. */
  const same = $derived.by(() => {
    const [one] = songs;
    if (goesOn || one === undefined || songs.length < 2 || !shown.includes("format")) return undefined;
    const said = formatFrom(one);
    return songs.every((t) => t.streamed === one.streamed && formatFrom(t) === said) ? said : undefined;
  });
  const has = (c: Column): boolean => shown.includes(c) && (c !== "format" || same === undefined);
  /** Picking by taps, begun from a row's menu; in the user's own order the rows then have handles. */
  let picking = $state(false);
  const grips = $derived(picking && move !== undefined);
  const template = $derived(columnsFor(has, { narrow, grips }));

  /** Rows picked with Ctrl and Shift; the menu then acts on all of them (lib/actions/selection.ts). */
  let chosen: Selection = $state.raw(NONE);
  /** The row the arrow keys are on. */
  let active = $state(0);
  $effect(() => {
    chosen = within(chosen, tracks.length);
  });

  /** The songs of these rows as one subject; one row plays from there in its list. */
  function subject(rows: readonly number[]): Extract<Subject, { kind: "songs" }> {
    const picked = rows.flatMap((i) => {
      const t = tracks[i];
      return t === undefined || isGap(t) ? [] : [t];
    });
    const one = rows.length === 1 ? rows[0] : undefined;
    return { kind: "songs", tracks: picked, place: place(rows), ...(one === undefined ? {} : { start: () => { start(one); }, pick: () => { picking = true; chosen = pick(NONE, one, { shift: false, toggle: false }); } }) };
  }

  /** The menu of a row, or of all picked rows when it is one of them. */
  function menuAt(e: MouseEvent, i: number): void {
    const t = target(chosen, i);
    chosen = t.selection;
    active = i;
    const row = tracks[i];
    if (row !== undefined && isGap(row) && t.rows.length === 1) row.more?.(e);
    else openMenu(e, subject(t.rows));
  }

  const pickedRows = $derived([...chosen.picked].toSorted((a, b) => a - b));
  const stop = (): void => {
    chosen = NONE;
    picking = false;
  };

  /** These rows before row `to`; what is picked stays picked where it went. */
  function put(rows: readonly number[], to: number): void {
    const { at, same } = movedTo(rows, to);
    if (same || move === undefined) return;
    move(rows, to);
    chosen = picking || rows.length > 1 ? { picked: new Set(rows.map((_, k) => at + k)), anchor: at } : NONE;
  }

  const mods = (e: MouseEvent | KeyboardEvent): { shift: boolean; toggle: boolean } => ({ shift: e.shiftKey, toggle: e.ctrlKey || e.metaKey });

  /** A click on the row's own buttons plays, unless Ctrl or Shift is held: then it picks. */
  function playOrPick(e: MouseEvent, i: number): void {
    if (picking || e.shiftKey || e.ctrlKey || e.metaKey) return;
    e.stopPropagation();
    start(i);
  }

  /** A link in the row goes (links.ts). On a phone a tap plays, as every phone player does; Ctrl and
   *  Shift pick, with a mouse. */
  function rowClick(e: MouseEvent, i: number): void {
    if (onLink(e)) return;
    if (picking) {
      chosen = pick(chosen, i, { shift: e.shiftKey, toggle: true });
      return;
    }
    if (narrow && !e.shiftKey && !e.ctrlKey && !e.metaKey) {
      start(i);
      return;
    }
    chosen = pick(chosen, i, mods(e));
    active = i;
  }

  let table: HTMLElement | undefined = $state();
  const sight = new InSight({ list: () => table, height: () => height, count: () => tracks.length, end: () => { more?.(); } });
  const order = new Reorder({
    list: () => table, height: () => height, count: () => tracks.length,
    done: (from, to) => { put(target(chosen, from).rows, to > from ? to + 1 : to); },
  });
  /** The rows drawn: those in sight, and the one held, whose handle has the finger. */
  const drawn = $derived.by(() => {
    // An album of several discs is short enough to be there whole.
    if (heads.length > 0) return tracks.map((t, i) => ({ t, i }));
    const seen = tracks.slice(sight.first, sight.last).map((t, k) => ({ t, i: sight.first + k }));
    const t = order.from === undefined ? undefined : tracks[order.from];
    return t === undefined || order.from === undefined || seen.some((s) => s.i === order.from) ? seen : [...seen, { t, i: order.from }];
  });

  /** The row Tab comes to: the one the arrows are on, or a middle one of those drawn once that one is out of sight
   *  or gone with a shorter list. */
  const reached = $derived(drawn.some((d) => d.i === active) ? active : drawn[Math.floor(drawn.length / 2)]?.i);

  /** Arrows move, Shift+arrows pick, Enter plays, Delete takes out, Ctrl+A picks all, Ctrl+C copies,
   *  Ctrl+X also takes out, Escape lets go. */
  function keys(e: KeyboardEvent): void {
    // A key on one of the row's own buttons is that button's.
    if (!(e.target instanceof HTMLElement) || !e.target.matches("[role=row]")) return;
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
    if (e.key === "Escape" && (picking || chosen.picked.size > 0)) {
      e.preventDefault();
      stop();
      return;
    }
    const s = subject(chosen.picked.size > 0 ? pickedRows : [active]);
    if (s.tracks.length === 0) {
      if (e.key === "Enter") start(active);
      return;
    }
    const key = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && (key === "c" || key === "x")) {
      e.preventDefault();
      clip.copy(s.tracks);
      if (key === "x" && actionsFor(s, can(s)).includes("removeFromPlaylist")) runHere("removeFromPlaylist", s, e);
      return;
    }
    const action = keyAction(e.key, s, can(s));
    if (action !== undefined) runHere(action, s, e);
  }

  /** Bring the row into sight (it may not be drawn yet), then give it the focus. */
  function focusRow(i: number): void {
    active = i;
    const view = table?.closest("[data-view]");
    if (table === undefined || view === null || view === undefined) return;
    const top = table.getBoundingClientRect().top - view.getBoundingClientRect().top + view.scrollTop + topOf(i);
    if (top < view.scrollTop + 40) view.scrollTop = top - 40;
    else if (top + height > view.scrollTop + view.clientHeight) view.scrollTop = top + height - view.clientHeight;
    requestAnimationFrame(() => { table?.querySelector<HTMLElement>(`[data-row="${String(i)}"]`)?.focus({ preventScroll: true }); });
  }

  /** The rows dragged with a mouse, and the gap they are over. */
  let dragged: readonly number[] = $state.raw([]);
  let over: number | undefined = $state();

  /** The gap nearest to the pointer. The list's own rows go nowhere in it unless the order is the user's. */
  function aim(e: DragEvent): void {
    if (dragged.length === 0 ? insert === undefined || drag.tracks === undefined : move === undefined) {
      if (dragged.length > 0) e.stopPropagation();
      return;
    }
    if (table === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.dataTransfer !== null) e.dataTransfer.dropEffect = dragged.length === 0 ? "copy" : "move";
    over = Math.max(0, Math.min(tracks.length, Math.round((e.clientY - table.getBoundingClientRect().top) / height)));
  }

  function drop(e: DragEvent): void {
    const [to, rows, songs] = [over, dragged, drag.tracks];
    letGo();
    if (to === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    if (rows.length > 0) put(rows, to);
    else if (songs !== undefined) insert?.(songs, to);
  }

  const letGo = (): void => {
    dragged = [];
    over = undefined;
    drag.end();
  };

  /** Dragging a picked row takes all picked rows along: here, to a playlist or to the queue. */
  function dragStart(e: DragEvent, i: number): void {
    const t = target(chosen, i);
    chosen = t.selection;
    drag.start(e, subject(t.rows).tracks);
    dragged = t.rows;
  }

  /** A row swiped aside joins the queue, as in every phone player. */
  function queue(t: Track): void {
    player.enqueue([t.id]);
  }

  $effect(() => {
    learn(songs);
  });
</script>

<div class="songs" class:narrow class:on={goesOn} bind:clientWidth={width} style:--cols={template} style:--row="{height}px">
  {#if !narrow}
    <SongHead {template} {has} {same} {grips} />
  {/if}
  <div bind:this={table} class="rows" role="grid" aria-label="Songs" aria-rowcount={tracks.length} aria-multiselectable="true" tabindex="-1" class:list-moving={order.from !== undefined} style:height="{topOf(tracks.length)}px" ondragover={aim} ondrop={drop} ondragleave={(e) => { if (!(e.relatedTarget instanceof Node && table?.contains(e.relatedTarget))) over = undefined; }}>
    {#if over !== undefined}<i class="here" style:top="{over * height}px"></i>{/if}
    {#each heads as [at, disc] (at)}
      <div class="disc" role="row" style:top="{topOf(at) - HEAD}px" style:height="{HEAD}px"><span role="gridcell"><DiscHead {disc} play={playDisc === undefined ? undefined : () => { playDisc(disc); }} /></span></div>
    {/each}
    {#each drawn as { t, i } (i)}
      {@const now = playing.has(i)}
      <div
        class="row song-row"
        class:now
        class:away={offline.available && !live.connected && (isGap(t) || !offline.has(t.id))}
        class:picked={chosen.picked.has(i)}
        class:dragged={dragged.includes(i) || (order.from !== undefined && order.from !== i && chosen.picked.has(order.from) && chosen.picked.has(i))}
        class:row-held={order.from === i}
        role="row"
        aria-rowindex={i + 1}
        aria-selected={chosen.picked.has(i)}
        tabindex={i === reached ? 0 : -1}
        data-row={i}
        draggable={mouse.current && order.from === undefined}
        ondragstart={(e) => { dragStart(e, i); }}
        ondragend={letGo}
        style:top="{order.from === i ? order.top : topOf(i)}px"
        style:translate={order.from === undefined ? undefined : `0 ${String(order.aside(i))}px`}
        onclick={(e) => { rowClick(e, i); }}
        oncontextmenu={(e) => { menuAt(e, i); }}
        ondblclick={() => { if (!picking) start(i); }}
        onfocus={() => { active = i; }}
        onkeydown={keys}
        {@attach swipe({ ways: { right: () => { if (!isGap(t)) queue(t); } }, share: 0.5, off: () => picking || isGap(t) })}
      >
        <!-- Buttons may stand in a grid's cell, not in a listbox's option: a screen reader wouldn't reach them there. -->
        <div class="cell" role="gridcell">
          <SongCells {t} {i} {now} {narrow} {numbered} {has} play={(e) => { playOrPick(e, i); }} menu={(e) => { menuAt(e, i); }} doubt={doubt?.(i)} />
          {#if grips}<button type="button" class="grip" data-grip tabindex="-1" aria-label="Move {t.title}" onpointerdown={(e) => { order.grab(e, i); }} onclick={(e) => { e.stopPropagation(); }}><Icon name="grip" /></button>{/if}
        </div>
      </div>
    {/each}
  </div>
  {@render foot?.()}
  {#if picking || chosen.picked.size > 1}<PickedBar subject={subject(pickedRows)} all={() => { chosen = all(tracks.length); }} close={stop} />{/if}
</div>

<style>
  .songs {
    padding: 0 18px 24px;
  }
  .on {
    padding-bottom: 0;
  }
  .row {
    display: grid;
    grid-template-columns: var(--cols);
    gap: 14px;
    align-items: center;
    padding: 0 10px;
  }
  /* Its parts are the row's columns. */
  .cell {
    display: contents;
  }
  .rows {
    position: relative;
  }
  .row {
    position: absolute;
    inset-inline: 0;
    height: var(--row);
    touch-action: pan-y;
    border-radius: var(--radius-control);
  }
  .disc {
    position: absolute;
    inset-inline: 0;
    padding: 0 10px;
  }
  .disc span {
    display: flex;
    gap: 6px;
    align-items: center;
    height: 100%;
  }
  /* Not on this device, and the server can't be reached. */
  .away {
    opacity: 0.45;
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

  .narrow {
    overflow-x: clip;
    padding-inline: 8px;
  }
  .narrow .row {
    gap: 10px;
    padding-inline: 8px 0;
  }
  /* Comes into sight behind a row swiped aside. */
  .narrow .row::before {
    content: "+ Queue";
    position: absolute;
    inset-inline-end: 100%;
    padding-inline-end: 14px;
    color: var(--accent);
    font-size: var(--size-small);
    font-weight: 700;
    white-space: nowrap;
  }
</style>
