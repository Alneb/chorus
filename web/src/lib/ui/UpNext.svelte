<script lang="ts">
  // What plays after this song: first what the user queued, then the rest of the list, as long as it
  // is. Rows go anywhere among them: by their handle with a finger or a mouse, several at once when
  // picked, or dragged to a playlist with a mouse. A finger swipes one out of the queue.
  import { untrack } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import type { Schemas } from "../api/client";
  import { clip } from "../clip.svelte";
  import { live } from "../live.svelte";
  import { track as fetchTrack, type Track } from "../data";
  import { clock, count, span } from "../format";
  import { notices } from "../notices.svelte";
  import { player, type EntryId, type QueueEntry } from "../player";
  import type { Place, Subject } from "../actions/model";
  import { newPlaylist, openMenu } from "./actions";
  import { menu } from "./menu.svelte";
  import { drag, songDrop } from "./drag.svelte";
  import Cover from "./Cover.svelte";
  import GoOn from "./GoOn.svelte";
  import Icon from "./Icon.svelte";
  import { InSight } from "./inSight.svelte";
  import { land, lineUp, type Row } from "./lineup";
  import { onLink } from "./links";
  import PastQueues from "./PastQueues.svelte";
  import PickedBar from "./PickedBar.svelte";
  import { Reorder } from "./reorder.svelte";
  import SongNames from "./SongNames.svelte";
  import { swipe } from "./swipe";

  const ROW = 56;
  const mouse = new MediaQuery("pointer: fine");
  /** Counts up when a move wasn't confirmed: the list is shown as the player has it again. */
  let again = $state(0);
  /** A row let go stays where it was put until the player answers with its own list. */
  let rows: Row[] = $derived.by(() => {
    void again;
    return lineUp(player.queued, player.following);
  });
  const entries = $derived(rows.flatMap((r) => ("entry" in r ? [r.entry] : [])));
  let list: HTMLElement | undefined = $state();
  const sight = new InSight({ list: () => list, height: () => ROW, count: () => rows.length });

  // --- Picking -----------------------------------------------------------------------------------
  let picked: ReadonlySet<EntryId> = $state.raw(new Set());
  let anchor: EntryId | undefined;
  /** The row the arrow keys are at. */
  let at: EntryId | undefined = $state();
  /** Picking by taps, begun from a row's menu. */
  let picking = $state(false);
  const chosen = $derived(entries.filter((e) => picked.has(e.id)));
  const stop = (): void => {
    picked = new Set();
    picking = false;
  };
  function pick(id: EntryId, shift: boolean, toggle: boolean): void {
    const [a, b] = [entries.findIndex((e) => e.id === anchor), entries.findIndex((e) => e.id === id)];
    if (shift && a >= 0) {
      picked = new Set(entries.slice(Math.min(a, b), Math.max(a, b) + 1).map((e) => e.id));
      at = id;
      return;
    }
    const others = toggle ? [...picked].filter((e) => e !== id) : [];
    picked = new Set(toggle && picked.has(id) ? others : [...others, id]);
    anchor = at = id;
  }
  /** What a row's menu or handle acts on: all picked rows when it is one of them. */
  const held = (id: EntryId): ReadonlySet<EntryId> => (picked.has(id) ? picked : new Set([id]));

  // --- Moving ------------------------------------------------------------------------------------
  let unsure: ReturnType<typeof setTimeout> | undefined;
  function letGo(from: number, to: number): void {
    const row = rows[from];
    if (row === undefined || !("entry" in row)) return;
    const landing = land(rows, from, to, held(row.entry.id));
    if (landing === undefined) return;
    rows = landing.rows;
    player.arrange(landing.entries, landing.beside, landing.after);
    clearTimeout(unsure);
    unsure = setTimeout(() => again++, 5000);
  }
  $effect(() => () => { clearTimeout(unsure); });
  const order = new Reorder({ list: () => list, height: () => ROW, count: () => rows.length, first: 1, done: letGo });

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
    if (gap !== undefined) letGo(dragged, gap > dragged ? gap - 1 : gap);
    dragged = gap = undefined;
    drag.end();
  }

  // --- Rows --------------------------------------------------------------------------------------
  let known: ReadonlyMap<string, Track> = $state.raw(new Map());
  /** Songs whose names couldn't be read: not asked for again until somebody does, or the server is back. */
  let failed: ReadonlySet<string> = $state.raw(new Set());
  const retry = (): void => { failed = new Set(); };
  $effect(() => {
    if (live.connected) untrack(retry);
  });
  /** What played before this song, the last one first and one played again at once only once: shown in
   *  place of what is next when asked for. */
  let back = $state(false);
  const before = $derived(back ? player.played.filter((e, i, all) => e.track !== all[i + 1]?.track).toReversed() : []);
  /** With repeat on, the list begins again after its end; its first songs are shown. */
  const AGAIN = 50;
  const round = $derived(player.again.slice(0, AGAIN));
  /** The rows drawn: those in sight, and the one held, whose handle has the pointer. */
  const drawn = $derived.by(() => {
    const seen = rows.slice(sight.first, sight.last).map((row, k) => ({ row, i: sight.first + k }));
    const row = order.from === undefined ? undefined : rows[order.from];
    return row === undefined || order.from === undefined || seen.some((s) => s.i === order.from) ? seen : [...seen, { row, i: order.from }];
  });
  const wanted = $derived([...before, ...round, ...drawn.flatMap(({ row }) => ("entry" in row ? [row.entry] : [])), ...chosen]);
  $effect(() => {
    const missing = [...new Set(wanted.map((e) => e.track))].filter((id) => !known.has(id) && !failed.has(id));
    if (missing.length === 0) return;
    let current = true;
    void Promise.all(missing.map((id) => fetchTrack(id).catch(() => undefined))).then((all) => {
      const got = all.flatMap((t, i) => (t === undefined ? [] : [[missing[i] ?? t.id, t] as const]));
      if (!current) return;
      if (got.length < all.length) failed = new Set([...failed, ...missing.filter((_, i) => all[i] === undefined)]);
      if (got.length > 0) known = new Map([...known, ...got]);
    });
    return () => {
      current = false;
    };
  });

  const tracksOf = (some: readonly QueueEntry[]): Track[] => some.flatMap((e) => known.get(e.track) ?? []);

  /** How long it all plays: counted once every song of it is known. */
  const lasts = $derived.by(() => {
    const songs = entries.map((e) => known.get(e.track));
    return songs.length === 0 || songs.some((t) => t === undefined) ? undefined : span(songs.reduce((ms, t) => ms + (t?.duration_ms ?? 0), 0));
  });

  /** This song and all that follows, under a name. */
  async function save(): Promise<void> {
    const songs = await Promise.all(entries.map(async (e) => known.get(e.track) ?? (await fetchTrack(e.track))));
    await newPlaylist([...(player.track === undefined ? [] : [player.track]), ...songs], "Save the queue as a playlist");
  }

  /** These entries as one subject; a single one also knows its neighbours. */
  function subject(some: readonly QueueEntry[]): Extract<Subject, { kind: "songs" }> {
    const ids = some.map((e) => e.id);
    const one = some.length === 1 ? some[0] : undefined;
    const at = one === undefined ? -1 : entries.findIndex((e) => e.id === one.id);
    const [up, down] = at < 0 ? [undefined, undefined] : [entries[at - 1]?.id, entries[at + 1]?.id];
    const mine = new Set(player.queued.map((e) => e.id));
    const place: Place = { in: "queue", entries: ids, queued: ids.every((id) => mine.has(id)), ...(up === undefined ? {} : { up }), ...(down === undefined ? {} : { down }) };
    const start = one === undefined ? {} : { start: () => { player.jump(one.id); }, pick: () => { picking = true; picked = new Set([one.id]); anchor = one.id; } };
    return { kind: "songs", tracks: tracksOf(some), place, ...start };
  }

  function more(ev: MouseEvent, e: QueueEntry): void {
    if (!known.has(e.track) && (!picked.has(e.id) || chosen.length === 1)) {
      menu.open(ev, [
        { label: "Try again", icon: "repeat", act: retry },
        { label: "Remove from the queue", icon: "minus", act: () => { player.remove([e.id]); } },
      ]);
      return;
    }
    openMenu(ev, subject(picked.has(e.id) ? chosen : [e]));
  }

  /** With a finger a tap plays, or picks while picking; a mouse picks and a double click plays. */
  function click(ev: MouseEvent, e: QueueEntry): void {
    if (onLink(ev)) return;
    if (picking) pick(e.id, false, true);
    else if (mouse.current) pick(e.id, ev.shiftKey, ev.ctrlKey || ev.metaKey);
    else player.jump(e.id);
  }

  /** The arrows: the next row up or down, with Shift all the way to it. */
  function step(by: number, shift: boolean): void {
    const from = entries.findIndex((e) => e.id === at && picked.has(e.id));
    const to = entries[from < 0 ? (by > 0 ? 0 : entries.length - 1) : Math.max(0, Math.min(entries.length - 1, from + by))];
    if (to === undefined) return;
    pick(to.id, shift, false);
    // The rows come and go as the list scrolls, so the list has the focus.
    list?.focus({ preventScroll: true });
    requestAnimationFrame(() => { list?.querySelector(`#${rowId(to.id)}`)?.scrollIntoView({ block: "nearest" }); });
  }
  const rowId = (id: EntryId): string => `next-${id}`;

  /** The picked rows together, one place up or down. */
  function shove(by: number): void {
    const held = rows.flatMap((r, i) => ("entry" in r && picked.has(r.entry.id) ? [i] : []));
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
    else if (ctrl && key === "a") picked = new Set(entries.map((e) => e.id));
    else if (ev.key === "Escape" && picked.size > 0) stop();
    else if (chosen.length === 0) return;
    else if (ctrl && (key === "c" || key === "x")) {
      clip.copy(tracksOf(chosen));
      if (key === "x") player.remove(chosen.map((e) => e.id));
    } else if (ev.key === "Delete" || ev.key === "Backspace") {
      player.remove(chosen.map((e) => e.id));
      stop();
    } else if (ev.key === "Enter" && chosen[0] !== undefined) player.jump(chosen[0].id);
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
</script>

{#snippet song(e: Schemas["Entry"], t: Track | undefined)}
  <button type="button" class="pic" tabindex="-1" aria-label="Play {t?.title ?? ''}" disabled={t === undefined || picking} onclick={(ev) => { ev.stopPropagation(); player.jump(e.id); }}><Cover url={t?.cover_url} name={t?.album ?? " "} size={40} /></button>
  {#if t !== undefined}<SongNames {t} album={false} from={t} />{:else if failed.has(e.track)}<span class="names unread"><b class="cut">This song’s name couldn’t be read</b><button type="button" onclick={(ev) => { ev.stopPropagation(); retry(); }}>Try again</button></span>{:else}<b class="names">…</b>{/if}
  <small class="figures">{clock(t?.duration_ms)}</small>
{/snippet}

<!-- The way to what played and back, at the end of the first heading. -->
{#snippet turn()}
  {#if player.played.length > 0 || back || entries.length === 0}
    <button type="button" class="small" class:turn={back || entries.length === 0} aria-label={back ? "Next songs" : "Played before"} title={back ? "Next songs" : "Played before"} onclick={() => { stop(); back = !back; }}><Icon name={back ? "queue" : "history"} size={17} />{#if back || entries.length === 0}{back ? "Next songs" : "Played before"}{/if}</button>
  {/if}
{/snippet}

<!-- Songs of the list that aren't next: a tap plays one. -->
{#snippet beside(list: readonly QueueEntry[])}
  <ol>
    {#each list as e, i (`${String(i)}:${String(e.id)}`)}
      {@const t = known.get(e.track)}
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
      <li class="row earlier" onclick={(ev) => { if (t !== undefined && !onLink(ev)) player.jump(e.id); }} oncontextmenu={(ev) => { if (t !== undefined) openMenu(ev, { kind: "songs", tracks: [t], place: { in: "list" }, start: () => { player.jump(e.id); } }); }}>
        {@render song(e, t)}
      </li>
    {/each}
  </ol>
{/snippet}

<!-- Songs dragged from any list join the queue here. -->
<div class="drop" {@attach songDrop((tracks) => { if (dragged === undefined) player.enqueue(tracks.map((x) => x.id)); })}>
{#if back}
  <div class="head"><h3 aria-level="2">Played before</h3><span class="figures">{count(before.length, "song")}</span>{@render turn()}</div>
  {@render beside(before)}
  <PastQueues />
{:else if entries.length === 0}
  <div class="head"><h3 aria-level="2">Next</h3>{@render turn()}</div>
  {#if round.length === 0}<p><small>Nothing after this song. Songs you queue come here.</small></p>{/if}
{:else}
  <div
    class="rows" class:list-moving={order.from !== undefined} bind:this={list} role="grid" aria-label="Next songs" aria-rowcount={rows.length} aria-multiselectable="true" tabindex="0"
    aria-activedescendant={at !== undefined && picked.has(at) ? rowId(at) : undefined}
    style:height="{rows.length * ROW}px" ondragover={aim} ondrop={drop} onkeydown={keys}
  >
    {#if gap !== undefined}<i class="here" style:top="{gap * ROW}px"></i>{/if}
    {#each drawn as { row, i } ("entry" in row ? row.entry.id : row.head)}
      {#if "head" in row}
        <div class="head over" class:first={i === 0} role="row" aria-rowindex={i + 1} style:top="{i * ROW}px" style:translate="0 {order.aside(i)}px">
          <div class="cell" role="gridcell">
          <h3 aria-level="2">{row.head === "queued" ? "In your queue" : "Next"}</h3><span class="figures cut">{count(row.head === "queued" ? player.queued.length : player.following.length, "song")}{lasts !== undefined && rows.length === entries.length + 1 ? ` · ${lasts}` : ""}</span>
          {#if row.head === "queued"}<button type="button" class="small" onclick={player.clearQueued}>Clear</button>{/if}
          {#if i === 0}
            <button type="button" class="small" aria-label="Save as a playlist" title="Save as a playlist" onclick={() => { notices.attempt(save()); }}><Icon name="playlists" size={17} /></button>
            {@render turn()}
          {/if}
          </div>
        </div>
      {:else}
        {@const e = row.entry}
        {@const t = known.get(e.track)}
        {@const mine = order.from === i}
        <div
          class="row place" class:row-held={mine} class:along={order.from !== undefined && !mine && picked.has(e.id) && rows[order.from] !== undefined && held(e.id).size > 1}
          class:picked={picked.has(e.id)} id={rowId(e.id)} role="row" aria-rowindex={i + 1} aria-selected={picked.has(e.id)} tabindex="-1"
          style:top="{mine ? order.top : i * ROW}px" style:translate="0 {order.aside(i)}px"
          draggable={mouse.current && order.from === undefined}
          ondragstart={(ev) => { dragged = i; drag.start(ev, tracksOf(picked.has(e.id) ? chosen : [e])); }}
          ondragend={() => { dragged = gap = undefined; drag.end(); }}
          oncontextmenu={(ev) => { more(ev, e); }}
          onclick={(ev) => { click(ev, e); }}
          onkeydown={undefined}
          ondblclick={(ev) => { if (mouse.current && !onLink(ev)) player.jump(e.id); }}
          {@attach swipe({ ways: { left: () => { player.remove([e.id]); }, right: () => { player.remove([e.id]); } }, leaves: ["left", "right"], off: () => picking || order.from !== undefined })}
        >
          <div class="cell" role="gridcell">
          {@render song(e, t)}
          <button type="button" class="round more" aria-label="More about {t?.title ?? 'this song'}" onclick={(ev) => { ev.stopPropagation(); more(ev, e); }}><Icon name="more" /></button>
          <button type="button" class="grip" data-grip aria-label="Move {t?.title ?? 'this song'}" title="Drag to move" onpointerdown={(ev) => { order.grab(ev, i); }} onclick={(ev) => { ev.stopPropagation(); }} onkeydown={(ev) => { nudge(ev, i); }}><Icon name="grip" /></button>
          </div>
        </div>
      {/if}
    {/each}
  </div>
{/if}
{#if round.length > 0 && !back}
  <h4 aria-level="3">Again from the start<span class="figures">{count(player.again.length, "song")}</span></h4>
  {@render beside(round)}
{/if}
{#if !back && round.length === 0}<div class="on switched"><GoOn /></div>{/if}
{#if picking || chosen.length > 1}<PickedBar subject={subject(chosen)} all={() => { picked = new Set(entries.map((e) => e.id)); }} close={stop} />{/if}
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
  .head span {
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
  .small:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .turn {
    margin-inline: auto -8px;
  }
  .head span + .turn,
  .small + .turn {
    margin-inline-start: 0;
  }
  @media (pointer: coarse) {
    .small {
      min-height: 44px;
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
  .unread {
    display: grid;
    justify-items: start;
    min-width: 0;
  }
  .unread button {
    color: var(--accent);
    font-size: var(--size-small);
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
  .pic {
    --cover-radius: 6px;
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
    .place .cell > .figures {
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
    .place:hover .cell > .figures,
    .place:has(.more:focus-visible) .cell > .figures {
      visibility: hidden;
    }
  }
</style>
