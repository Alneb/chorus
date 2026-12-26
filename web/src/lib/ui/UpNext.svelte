<script lang="ts">
  // What plays after this song: first what the user queued, then the rest of the list, as long as it
  // is. Rows go anywhere among them: by their handle with a finger or a mouse, several at once when
  // picked, or dragged to a playlist with a mouse. A finger swipes one out of the queue.
  import { tick } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import { clip } from "../clip.svelte";
  import { count, span } from "../format";
  import { notices } from "../notices.svelte";
  import { earlier } from "../pastQueues";
  import { player, type EntryId, type QueueEntry } from "../player";
  import type { Place, Subject } from "../actions/model";
  import { newPlaylist, openMenu } from "./actions";
  import { menu } from "./menu.svelte";
  import { drag, songDrop } from "./drag.svelte";
  import GoOn from "./GoOn.svelte";
  import Icon from "./Icon.svelte";
  import { InSight } from "./inSight.svelte";
  import { land, lineUp, type Row } from "./lineup";
  import { onLink } from "./links";
  import PickedBar from "./PickedBar.svelte";
  import { QueueNames } from "./queueNames.svelte";
  import { QueuePicks } from "./queuePicks.svelte";
  import { radio } from "../radio.svelte";
  import QueueSong from "./QueueSong.svelte";
  import { Reorder } from "./reorder.svelte";
  import RadioBar from "./RadioBar.svelte";
  import { playingFrom } from "./playingFrom.svelte";
  import { swipe } from "./swipe";
  /** `titled`: nothing above says what this is. */
  const { titled }: { titled: boolean } = $props();

  const ROW = 56;
  const mouse = new MediaQuery("pointer: fine");
  /** The list as it stands while a row is held, and after it was let go until the player has it there: news of the
      queue (a radio chooses other songs, another device edits) would put another song under the hand. */
  let still: Row[] | undefined = $state.raw();
  const rows = $derived(still ?? lineUp(player.queued, player.following));
  const entries = $derived(rows.flatMap((r) => ("entry" in r ? [r.entry] : [])));
  let list: HTMLElement | undefined = $state();
  const sight = new InSight({ list: () => list, height: () => ROW, count: () => rows.length });

  const picks = new QueuePicks(() => entries);

  // --- Moving ------------------------------------------------------------------------------------
  /** Counts what the list stands still for: only the last one lets it go on. */
  let holds = 0;
  function hold(on: boolean): void {
    holds++;
    still = on ? rows : undefined;
  }
  function letGo(from: number, to: number): void {
    const row = rows[from];
    const landing = row === undefined || !("entry" in row) ? undefined : land(rows, from, to, picks.held(row.entry.id));
    if (landing === undefined) {
      hold(false);
      return;
    }
    still = landing.rows;
    const mine = ++holds;
    const over = (): void => { if (holds === mine) still = undefined; };
    const seen = landing.rows.flatMap((r) => ("entry" in r ? [r.entry] : []));
    void player.arrange(landing.entries, landing.beside, landing.after, seen).then(over);
    // Without the server the answer may take long, and the list goes on meanwhile.
    setTimeout(over, 5000);
  }
  const order = new Reorder({ list: () => list, height: () => ROW, count: () => rows.length, first: 1, holds: hold, done: letGo });

  /** A row dragged with a mouse, and the gap it is over. */
  let dragged: number | undefined = $state();
  let gap: number | undefined = $state();
  function aim(e: DragEvent): void {
    if (dragged === undefined || list === undefined) return;
    e.preventDefault();
    gap = Math.max(1, Math.min(rows.length, Math.round((e.clientY - list.getBoundingClientRect().top) / ROW)));
  }
  function drop(e: DragEvent): void {
    if (dragged === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    if (gap === undefined) hold(false);
    else letGo(dragged, gap > dragged ? gap - 1 : gap);
    dragged = gap = undefined;
    drag.end();
  }

  // --- Rows --------------------------------------------------------------------------------------
  /** With repeat on, the list begins again after its end; its first songs are shown. */
  const AGAIN = 50;
  /** Songs shown of what played before, over the queue: hidden until they are asked for. */
  const BEFORE = 100;
  let showing = $state(false);
  let shows: HTMLElement | undefined = $state();
  /** One played again at once is there only once. */
  const before = $derived(player.played.filter((e, i, all) => e.track !== all[i + 1]?.track).slice(-BEFORE));
  async function look(): Promise<void> {
    showing = !showing;
    await tick();
    // The last ones are seen at once, the others by scrolling up.
    if (showing) shows?.scrollIntoView({ block: "center" });
  }
  const round = $derived(player.again.slice(0, AGAIN));
  /** The rows drawn: those in sight, and the one held or dragged, which has the pointer: gone from the page, it would
      never say that it was let go. */
  const drawn = $derived.by(() => {
    const seen = rows.slice(sight.first, sight.last).map((row, k) => ({ row, i: sight.first + k }));
    const i = order.from ?? dragged;
    const row = i === undefined ? undefined : rows[i];
    return row === undefined || i === undefined || seen.some((s) => s.i === i) ? seen : [...seen, { row, i }];
  });
  const names = new QueueNames(() => [...(showing ? before : []), ...round, ...drawn.flatMap(({ row }) => ("entry" in row ? [row.entry] : [])), ...picks.chosen]);

  /** How long it all plays: counted once every song of it is known. */
  const lasts = $derived.by(() => {
    const songs = entries.map((e) => names.of(e));
    return songs.length === 0 || songs.some((t) => t === undefined) ? undefined : span(songs.reduce((ms, t) => ms + (t?.duration_ms ?? 0), 0));
  });

  /** This song and all that follows, under a name. */
  async function save(): Promise<void> {
    const songs = await names.whole(entries);
    await newPlaylist([...(player.track === undefined ? [] : [player.track]), ...songs], "Save the queue as a playlist");
  }

  /** The queue as a whole; the earlier ones are out of the way here. */
  function whole(e: MouseEvent): void {
    const at = menu.place(e);
    menu.show(at, [
      ...(entries.length === 0 ? [] : [{ label: "Save as a playlist", icon: "playlists" as const, act: () => { notices.attempt(save()); } }]),
      { label: "Earlier queues…", icon: "history", act: () => { notices.attempt(past(at)); } },
    ], "Queue");
  }
  async function past(at: ReturnType<typeof menu.place>): Promise<void> {
    const all = await earlier();
    menu.show(at, all.length === 0 ? [{ label: "No earlier queue yet", act: () => undefined }] : all, "Earlier queues");
  }

  /** These entries as one subject; a single one also knows its neighbours. */
  function subject(some: readonly QueueEntry[]): Extract<Subject, { kind: "songs" }> {
    const ids = some.map((e) => e.id);
    const one = some.length === 1 ? some[0] : undefined;
    const at = one === undefined ? -1 : entries.findIndex((e) => e.id === one.id);
    const [up, down] = at < 0 ? [undefined, undefined] : [entries[at - 1]?.id, entries[at + 1]?.id];
    const mine = new Set(player.queued.map((e) => e.id));
    const place: Place = { in: "queue", entries: ids, queued: ids.every((id) => mine.has(id)), ...(up === undefined ? {} : { up }), ...(down === undefined ? {} : { down }) };
    const start = one === undefined ? {} : { start: () => { player.jump(one.id); }, pick: () => { picks.begin(one.id); } };
    return { kind: "songs", tracks: names.all(some), place, ...start };
  }

  function more(ev: MouseEvent, e: QueueEntry): void {
    if (names.of(e) === undefined && (!picks.picked.has(e.id) || picks.chosen.length === 1)) {
      menu.open(ev, [
        { label: "Try again", icon: "repeat", act: names.retry },
        { label: "Remove from the queue", icon: "minus", act: () => { player.remove([e.id]); } },
      ]);
      return;
    }
    const several = picks.picked.has(e.id) && picks.chosen.length > 1;
    openMenu(ev, subject(picks.picked.has(e.id) ? picks.chosen : [e]), several ? undefined : radio.why(e.id));
  }

  /** With a finger a tap plays, or picks while rows are being picked; a mouse picks and a double click plays. */
  function click(ev: MouseEvent, e: QueueEntry): void {
    if (onLink(ev)) return;
    if (picks.picking) picks.pick(e.id, false, true);
    else if (mouse.current) picks.pick(e.id, ev.shiftKey, ev.ctrlKey || ev.metaKey);
    else player.jump(e.id);
  }

  /** The arrows: the next row up or down, with Shift all the way to it. */
  function step(by: number, shift: boolean): void {
    const to = picks.beside(by);
    if (to === undefined) return;
    picks.pick(to, shift, false);
    // The rows come and go as the list scrolls, so the list has the focus.
    list?.focus({ preventScroll: true });
    requestAnimationFrame(() => { list?.querySelector(`#${rowId(to)}`)?.scrollIntoView({ block: "nearest" }); });
  }
  const rowId = (id: EntryId): string => `next-${id}`;

  /** The picked rows together, one place up or down. */
  function shove(by: number): void {
    const held = rows.flatMap((r, i) => ("entry" in r && picks.picked.has(r.entry.id) ? [i] : []));
    const from = by < 0 ? held[0] : held.at(-1);
    if (from !== undefined) letGo(from, Math.max(1, Math.min(rows.length - 1, from + by)));
  }

  function keys(ev: KeyboardEvent): void {
    const by = ev.key === "ArrowUp" ? -1 : ev.key === "ArrowDown" ? 1 : 0;
    const key = ev.key.toLowerCase();
    const ctrl = ev.ctrlKey || ev.metaKey;
    if (by !== 0 && !ctrl) {
      if (ev.altKey) shove(by);
      else step(by, ev.shiftKey);
    } else if (ctrl && key === "v" && clip.tracks.length > 0) player.enqueue(clip.tracks.map((t) => t.id));
    else if (ctrl && key === "a") picks.all();
    else if (ev.key === "Escape" && picks.picked.size > 0) picks.stop();
    else if (picks.chosen.length === 0) return;
    else if (ctrl && (key === "c" || key === "x")) {
      clip.copy(names.all(picks.chosen));
      if (key === "x") player.remove(picks.chosen.map((e) => e.id));
    } else if (ev.key === "Delete" || ev.key === "Backspace") {
      player.remove(picks.chosen.map((e) => e.id));
      picks.stop();
    } else if (ev.key === "Enter" && picks.chosen[0] !== undefined) player.jump(picks.chosen[0].id);
    else return;
    ev.preventDefault();
    ev.stopPropagation();
  }

  /** The handle by keyboard: one place up or down. */
  function nudge(ev: KeyboardEvent, i: number): void {
    const by = ev.key === "ArrowUp" ? -1 : ev.key === "ArrowDown" ? 1 : 0;
    if (by === 0) return;
    ev.preventDefault();
    ev.stopPropagation();
    letGo(i, Math.max(1, Math.min(rows.length - 1, i + by)));
  }

  const from = playingFrom();
  /** A radio is named above the list, by its bar. */
  const next = $derived(from.now === undefined || from.now.loose === true || radio.now !== undefined ? "Next" : `Next from ${from.now.name}`);
</script>

{#snippet ofAll()}
  <button type="button" class="small" aria-label="More about the queue" title="More" aria-haspopup="menu" onclick={whole}><Icon name="more" size={17} /></button>
{/snippet}

<!-- Songs of the list that aren't next: pressed anywhere, its names too, one plays. -->
{#snippet beside(list: readonly QueueEntry[])}
  <ol>
    {#each list as e, i (`${String(i)}:${String(e.id)}`)}
      {@const t = names.of(e)}
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
      <li class="row earlier" onclick={(ev) => { ev.preventDefault(); if (t !== undefined) player.jump(e.id); }} oncontextmenu={(ev) => { if (t !== undefined) openMenu(ev, { kind: "songs", tracks: [t], place: { in: "list" }, start: () => { player.jump(e.id); } }); }}>
        <QueueSong {e} {names} still={picks.picking} />
      </li>
    {/each}
  </ol>
{/snippet}

<!-- Songs dragged from any list join the queue here. -->
<div class="drop" {@attach songDrop((tracks) => { if (dragged === undefined) player.enqueue(tracks.map((x) => x.id)); })}>
{#if before.length > 0}
  {#if showing}{@render beside(before)}{/if}
  <button type="button" class="before" aria-expanded={showing} aria-label={showing ? "Hide previous songs" : `Show ${count(before.length, "previous song")}`} bind:this={shows} onclick={() => { notices.attempt(look()); }}>
    <span class="turn" class:up={!showing}><Icon name="forth" size={12} /></span>{showing ? "Hide" : `${String(before.length)} previous`}
  </button>
{/if}
{#if entries.length === 0}
  <RadioBar />
  <div class="head"><h3 class:hidden={!titled} aria-level="2">Next</h3><span></span>{@render ofAll()}</div>
  {#if round.length === 0}<p><small>Nothing after this song. Songs you queue come here.</small></p>{/if}
{:else}
  <RadioBar />
  <div
    class="rows" class:list-moving={order.from !== undefined} bind:this={list} role="grid" aria-label="Next songs" aria-rowcount={rows.length} aria-multiselectable="true" tabindex="0"
    aria-activedescendant={picks.at !== undefined && picks.picked.has(picks.at) ? rowId(picks.at) : undefined}
    style:height="{rows.length * ROW}px" ondragover={aim} ondrop={drop} onkeydown={keys}
  >
    {#if gap !== undefined}<i class="here" style:top="{gap * ROW}px"></i>{/if}
    {#each drawn as { row, i } ("entry" in row ? row.entry.id : row.head)}
      {#if "head" in row}
        <div class="head over" class:first={i === 0} role="row" aria-rowindex={i + 1} style:top="{i * ROW}px" style:translate="0 {order.aside(i)}px">
          <div class="cell" role="gridcell">
          <h3 class="cut" class:hidden={!titled && i === 0 && row.head !== "queued" && next === "Next"} aria-level="2">{row.head === "queued" ? "In your queue" : next}</h3><span class="figures cut">{count(row.head === "queued" ? player.queued.length : player.following.length, "song")}{lasts !== undefined && rows.length === entries.length + 1 ? ` · ${lasts}` : ""}</span>
          {#if row.head === "queued"}<button type="button" class="small" onclick={player.clearQueued}>Clear</button>{/if}
          {#if i === 0}
            {@render ofAll()}
          {/if}
          </div>
        </div>
      {:else}
        {@const e = row.entry}
        {@const t = names.of(e)}
        {@const mine = order.from === i}
        <div
          class="row place" class:row-held={mine} class:along={order.from !== undefined && !mine && picks.picked.has(e.id) && rows[order.from] !== undefined && picks.held(e.id).size > 1}
          class:picked={picks.picked.has(e.id)} id={rowId(e.id)} role="row" aria-rowindex={i + 1} aria-selected={picks.picked.has(e.id)} tabindex="-1"
          style:top="{mine ? order.top : i * ROW}px" style:translate="0 {order.aside(i)}px"
          draggable={mouse.current && order.from === undefined}
          ondragstart={(ev) => { hold(true); dragged = i; drag.start(ev, names.all(picks.picked.has(e.id) ? picks.chosen : [e])); }}
          ondragend={() => { if (dragged !== undefined) hold(false); dragged = gap = undefined; drag.end(); }}
          oncontextmenu={(ev) => { more(ev, e); }}
          onclick={(ev) => { click(ev, e); }}
          onkeydown={undefined}
          ondblclick={(ev) => { if (mouse.current && !onLink(ev)) player.jump(e.id); }}
          {@attach swipe({ ways: { left: () => { player.remove([e.id]); }, right: () => { player.remove([e.id]); } }, leaves: ["left", "right"], off: () => picks.picking || order.from !== undefined })}
        >
          <div class="cell" role="gridcell">
          <QueueSong {e} {names} still={picks.picking} />
          <button type="button" class="round more" aria-haspopup="menu" aria-label="More about {t?.title ?? 'this song'}" onclick={(ev) => { ev.stopPropagation(); more(ev, e); }}><Icon name="more" /></button>
          <button type="button" class="grip" data-grip aria-label="Move {t?.title ?? 'this song'}" title="Drag to move" onpointerdown={(ev) => { order.grab(ev, i); }} onclick={(ev) => { ev.stopPropagation(); }} onkeydown={(ev) => { nudge(ev, i); }}><Icon name="grip" /></button>
          </div>
        </div>
      {/if}
    {/each}
  </div>
{/if}
{#if round.length > 0}
  <h4 aria-level="3">Again from the start<span class="figures">{count(player.again.length, "song")}</span></h4>
  {@render beside(round)}
{/if}
<!-- A radio and a queue that repeats have no end. -->
{#if round.length === 0 && radio.now === undefined}<div class="on switched"><GoOn /></div>{/if}
{#if picks.picking || picks.chosen.length > 1}<PickedBar subject={subject(picks.chosen)} all={picks.all} close={picks.stop} />{/if}
</div>

<style>
  .on :global(.go-on) {
    display: flex;
    flex-direction: row-reverse;
    gap: 14px;
    align-items: center;
    justify-content: space-between;
    cursor: pointer;
  }
  .on {
    padding-block: 12px;
    color: var(--ink-soft);
  }
  /* Its parts are the row's own. */
  .cell {
    display: contents;
  }
  .drop {
    container-type: inline-size;
    min-height: 100%;
    border-radius: var(--radius-control);
  }
  p {
    margin-bottom: 4px;
  }
  /* The bar of what is picked lies over the end. */
  .rows .place {
    scroll-margin-block: 8px 64px;
  }
  .rows {
    position: relative;
    overflow-x: clip;
    margin: -12px -8px 0;
    outline: none;
  }
  .rows:focus-visible:not(:has(.picked)) {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
    border-radius: var(--radius-control);
  }
  .head {
    display: flex;
    align-items: center;
    height: 56px;
    margin: -12px 0 0;
    font-size: var(--size-text);
    font-weight: 700;
    color: var(--ink);
  }
  /* The tab above says it already. */
  .head .hidden + span {
    margin-inline-start: 0;
  }
  .over {
    position: absolute;
    inset-inline: 8px;
    margin: 0;
    padding-top: 12px;
  }
  /* A row like any other in the list's sums, but it needs less: the list begins higher. */
  .first {
    padding-top: 0;
  }
  /* In a narrow pane the count of songs gives way before the name. */
  .head h3 {
    min-width: 0;
  }
  .head span {
    flex: 0 100 auto;
    min-width: 0;
    color: var(--ink-soft);
    margin-inline: 8px auto;
    font-size: var(--size-small);
    font-weight: 500;
  }
  h4 {
    padding: 18px 0 8px;
    font-size: var(--size-small);
    font-weight: 700;
  }
  h4 span {
    margin-inline-start: 8px;
    color: var(--ink-soft);
    font-weight: 500;
  }
  .small {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 32px;
    padding: 0 10px;
    border-radius: var(--radius-control);
    color: var(--ink-soft);
    font-size: var(--size-small);
    font-weight: 600;
  }
  .before {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-bottom: 6px;
    padding: 2px 0;
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  .before:hover {
    color: var(--ink);
  }
  .turn {
    display: grid;
    rotate: 90deg;
  }
  .up {
    rotate: -90deg;
  }
  .small:hover {
    background: var(--hover);
    color: var(--ink);
  }
  @media (pointer: coarse) {
    .small {
      min-height: 44px;
    }
    .row .more {
      width: 44px;
    }
  }
  .row {
    display: grid;
    grid-template-columns: 40px 1fr auto;
    gap: 11px;
    align-items: center;
    min-width: 0;
    height: 56px;
    padding-inline-start: 8px;
    border-radius: var(--radius-control);
    cursor: default;
    outline: none;
  }
  .earlier {
    margin: 0 -8px;
    padding-inline-end: 8px;
  }
  .place {
    position: absolute;
    /* Aside takes it out of the queue; up and down scroll. */
    touch-action: pan-y;
    inset-inline: 0;
    grid-template-columns: 40px 1fr auto auto auto;
    gap: 0 2px;
  }
  .place :global(.names) {
    margin-inline: 9px 6px;
  }
  .along {
    opacity: 0.45;
  }
  .row:hover {
    background: var(--hover);
  }
  .picked,
  .picked:hover {
    background: color-mix(in oklab, var(--accent) 16%, transparent);
  }
  .here {
    position: absolute;
    z-index: 4;
    inset-inline: 8px;
    height: 3px;
    border-radius: 2px;
    background: var(--accent);
    translate: 0 -50%;
    pointer-events: none;
  }
  .more {
    width: 36px;
  }
  /* A mouse drags the row itself, and its menu takes the length's place while it is over the row:
     the titles have the room (owner, 2026-12-16). */
  @media (pointer: fine) {
    .place {
      grid-template-columns: 40px minmax(0, 1fr) 44px;
      padding-inline-end: 8px;
    }
    .place .cell > :global(.figures) {
      grid-area: 1 / 3;
      justify-self: end;
    }
    .more {
      grid-area: 1 / 3;
      justify-self: end;
      opacity: 0;
    }
    .grip {
      position: absolute;
      inset-inline-end: 52px;
      opacity: 0;
      pointer-events: none;
    }
    .place:hover .more,
    .more:focus-visible,
    .grip:focus-visible {
      opacity: 1;
    }
    .place:hover .cell > :global(.figures),
    .place:has(.more:focus-visible) .cell > :global(.figures) {
      visibility: hidden;
    }
  }
</style>
