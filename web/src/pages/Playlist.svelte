<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import type { Place } from "../lib/actions/model";
  import { playlist, type Entry, type Playlist, type Track } from "../lib/data";
  import { count, span } from "../lib/format";
  import { clip } from "../lib/clip.svelte";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { placed as placeFor } from "../lib/found";
  import { menu } from "../lib/ui/menu.svelte";
  import { add, arrange, editable, find, match, move, remove } from "../lib/playlists";
  import { openMenu } from "../lib/ui/actions";
  import { download, ownable } from "../lib/downloads";
  import Fetch from "../lib/ui/Fetch.svelte";
  import FindBox, { LONG } from "../lib/ui/FindBox.svelte";
  import { songDrop } from "../lib/ui/drag.svelte";
  import FollowedFrom from "../lib/ui/FollowedFrom.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import { keeping, ruling, sharing } from "../lib/ui/sharing.svelte";
  import Rules from "../lib/ui/Rules.svelte";
  import Load from "../lib/ui/Load.svelte";
  import Match from "../lib/ui/Match.svelte";
  import OnListenBrainz from "../lib/ui/OnListenBrainz.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Quad from "../lib/ui/Quad.svelte";
  import Sharing from "../lib/ui/Sharing.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import type { Gap } from "../lib/ui/gap";
  import { songKeys, sorts } from "../lib/ui/sorting.svelte";
  import { standing } from "../lib/standing.svelte";
  import { hasWords } from "../lib/search";
  import { OWN } from "../lib/view";
  import { chooseGuess, guessed, trackOf, unasked } from "../lib/song";
  import { CAUSES, causeOf, causes, type Cause } from "../lib/unsure";
  const { id }: { id: Schemas["PlaylistUid"] } = $props();
  let words = $state("");
  const finding = $derived(words.trim() !== "");
  /** The playlist whose songs nobody is sure of for this reason are shown alone. */
  let sifted: { of: typeof id; why: Cause } | undefined = $state.raw();

  // Asked again after each change, with the old list on screen until the new one is there.
  const load = $derived.by(() => {
    void changes.playlists;
    return async () => {
      const got = await playlist(id);
      notices.attempt(lookUp(got.entries));
      return got;
    };
  });

  /** Without a track, nobody could tell yet which song it is. */
  interface Row { entry: Entry; track?: Track }

  /** What plays an entry: its song, sure or the best guess (`track` from a server before `song`). */
  const playing = (e: Entry): Track | undefined => trackOf(e.song) ?? e.track ?? undefined;

  /** Why nobody is sure of an entry's song. */
  const why = (e: Entry): Cause | undefined => (playing(e) !== undefined && !guessed(e.song) ? undefined : causeOf(e.song));

  /** The songs in the order chosen; they play in the order shown. A best guess is a song like the
   *  others, with its “Guess”. What isn't found yet stands in its place in the list's own order, else last. */
  function here(entries: readonly Entry[]): Row[] {
    const all = entries.map((entry): Row => {
      const track = playing(entry);
      return track === undefined ? { entry } : { entry, track };
    });
    if (sorts.usual({ playlist: id })) return all;
    const held = all.flatMap(({ entry, track }) => (track === undefined ? [] : [{ entry, track }]));
    return [...sorts.arrange({ playlist: id }, held, ({ track, entry }) => ({ ...songKeys(track), added: entry.added_at })), ...all.filter((r) => r.track === undefined)];
  }

  const idsOf = (rows: readonly Row[]): Track["id"][] => rows.flatMap((r) => (r.track === undefined ? [] : [r.track.id]));

  /** The list from row `i` on; the rows without a song are left out. */
  function playFrom(rows: readonly Row[], i: number): void {
    player.play({ kind: "playlist", id }, idsOf(rows), idsOf(rows.slice(0, i)).length);
  }

  let busy: Entry["id"] | undefined = $state();
  /** The line whose song a person is asked for, with what the services said when they were asked already. */
  let asking: { entry: Entry; found?: Awaited<ReturnType<typeof find>> } | undefined = $state.raw();

  /** Looks a line's song up and plays the list from it; when no service has it, a person may say. */
  async function playGap(rows: readonly Row[], i: number): Promise<void> {
    const entry = rows[i]?.entry;
    if (entry === undefined || busy !== undefined) return;
    busy = entry.id;
    try {
      const found = await find(id, entry.id);
      const best = found.offers[0]?.hit;
      const track = found.track ?? (best === null || best === undefined ? undefined : await placeFor(best));
      if (track === undefined) {
        asking = { entry, found };
        return;
      }
      playFrom(rows.map((r) => (r.entry === entry ? { entry, track } : r)), i);
      changes.saw("playlists");
    } finally {
      busy = undefined;
    }
  }

  function gapMenu(e: MouseEvent, rows: readonly Row[], entry: Entry): void {
    menu.open(e, [
      { label: "Find it and play", icon: "play", act: () => { notices.attempt(playGap(rows, rows.findIndex((r) => r.entry === entry))); } },
      { label: "Choose the song…", icon: "search", act: () => { asking = { entry }; } },
      { label: "Remove from this playlist", icon: "minus", act: () => { notices.attempt(remove(id, [entry.id])); } },
    ], entry.hints.title ?? "A song not found yet");
  }

  /** What the table shows of a row. */
  function shown({ entry, track }: Row, rows: readonly Row[], mine: boolean): Track | Gap {
    if (track !== undefined) return track;
    const h = entry.hints;
    return {
      gap: true, id: entry.id, title: h.title ?? h.location ?? "Unnamed", artist: h.artist ?? "", album: h.album ?? "", duration_ms: h.duration_ms ?? null, why: CAUSES[why(entry) ?? "waiting"].row, busy: busy === entry.id,
      play: () => { notices.attempt(playGap(rows, rows.findIndex((r) => r.entry === entry))); },
      more: mine ? (e) => { gapMenu(e, rows, entry); } : undefined,
    };
  }

  const named = (r: Row): Pick<Track, "title" | "artist" | "album"> => r.track ?? { title: r.entry.hints.title ?? "", artist: r.entry.hints.artist ?? "", album: r.entry.hints.album ?? "" };

  /** The “Guess” of a row that is the best guess; the answer is kept when the list is one's own. */
  function doubt(rows: readonly Row[], i: number, mine: boolean): ((e: MouseEvent) => void) | undefined {
    const s = rows[i]?.entry.song;
    const entry = rows[i]?.entry;
    if (!guessed(s) || entry === undefined || !mine || standing.guest) return undefined;
    return (e) => { chooseGuess(e, s, entry.hints, (t) => match(id, entry.id, t.recording)); };
  }

  /** Songs on screen nobody looked up yet are looked up now, a few at a time (the background
   *  sweep does the rest). Asked once per entry and visit. */
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- bookkeeping, never shown
  const asked = new Set<Entry["id"]>();
  async function lookUp(entries: readonly Entry[]): Promise<void> {
    if (standing.guest) return;
    const due = entries.filter((e) => playing(e) === undefined && unasked(e.song) && !asked.has(e.id)).slice(0, 10);
    let changed = false;
    for (const e of due) {
      asked.add(e.id);
      const found = await find(id, e.id).catch(() => undefined);
      changed ||= found !== undefined && (found.outcome === "found" || found.outcome === "unsure");
    }
    if (changed) changes.saw("playlists");
  }

  /** Rows let go stay where they were put until the server's list is here (`of`: the list they were in). */
  let placed: { of: readonly Entry[]; rows: readonly Row[] } | undefined = $state.raw();

  function moveTo(entries: readonly Entry[], rows: readonly Row[], picked: readonly number[], to: number): void {
    const going = new Set(picked);
    const held = rows.filter((_, i) => going.has(i));
    const before = rows.find((_, i) => i >= to && !going.has(i));
    const stay = rows.filter((_, i) => !going.has(i));
    const at = before === undefined ? stay.length : stay.indexOf(before);
    const mine = { of: entries, rows: [...stay.slice(0, at), ...held, ...stay.slice(at)] };
    placed = mine;
    const sent = move(id, held.map((r) => r.entry.id), before?.entry.id ?? null);
    notices.attempt(sent.catch((e: unknown) => {
      if (placed === mine) placed = undefined;
      throw e;
    }));
  }

  /** Then the list is looked at in its own order, which is this one. */
  async function save(rows: readonly Row[]): Promise<void> {
    await arrange(id, rows.map((r) => r.entry.id));
    sorts.set({ playlist: id }, OWN);
  }

  /** Ctrl+V anywhere on the page adds the songs copied before at the end. */
  const pasting = (p: Playlist) => (): (() => void) => {
    const key = (e: KeyboardEvent): void => {
      const typing = e.target instanceof Element && e.target.closest("input, textarea, select") !== null;
      if (typing || e.defaultPrevented || !(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "v" || clip.tracks.length === 0) return;
      e.preventDefault();
      notices.attempt(add(p, clip.tracks));
    };
    window.addEventListener("keydown", key);
    return () => { window.removeEventListener("keydown", key); };
  };

  /** Where the picked rows sit: moving one only means something in the list's own order. */
  function placeOf(p: Playlist, rows: readonly Row[], picked: readonly number[], ordered: boolean): Place {
    const entries = picked.flatMap((i) => (rows[i] === undefined ? [] : [rows[i].entry.id]));
    const i = picked.length === 1 ? picked[0] : undefined;
    if (!ordered || i === undefined) return { in: "playlist", playlist: p, entries };
    const up = i > 0 ? rows[i - 1]?.entry.id : undefined;
    const down = i < rows.length - 1 ? (rows[i + 2]?.entry.id ?? null) : undefined;
    return { in: "playlist", playlist: p, entries, ...(up === undefined ? {} : { up }), ...(down === undefined ? {} : { down }) };
  }
</script>

<Load {load} last={() => playlist.last(id)}>
  {#snippet children({ playlist: p, entries, members, rules, on_listenbrainz: there })}
    {@const rows = placed?.of === entries ? placed.rows : here(entries)}
    {@const tracks = rows.flatMap((r) => (r.track === undefined ? [] : [r.track]))}
    {@const mine = editable(p)}
    {@const lost = rows.length - tracks.length}
    {@const doubts = causes(rows.filter((r) => why(r.entry) !== undefined).map((r) => r.entry.song))}
    {@const only = sifted?.of === id && doubts.some((d) => d.cause === sifted?.why) ? sifted.why : undefined}
    {@const part = finding || only !== undefined}
    {@const found = part ? rows.filter((r) => (only === undefined || why(r.entry) === only) && (!finding || hasWords(words, named(r)))) : rows}
    {@const ordered = mine && !part && sorts.usual({ playlist: id })}
    {@const ids = tracks.map((t) => t.id)}
    {@const long = tracks.reduce((s, t) => s + (t.duration_ms ?? 0), 0)}
    <PageHead title={p.name}>
      {#snippet picture()}<span class="covers"><Quad {tracks} name={p.name} size={216} /></span>{/snippet}
      <p class="soft">
        {count(entries.length, "song")}{lost === 0 ? "" : ` · ${lost} not found`}{long === 0 ? "" : ` · ${span(long)}`}{p.access === "owner" ? "" : ` · by ${p.owner}`}{members.length === 0 ? "" : ` · shared with ${count(members.length, "person", "people")}`}
      </p>
      {#if p.follows !== null && p.follows !== undefined}<FollowedFrom from={p.follows} />{/if}
      {#snippet acts()}
        <button type="button" class="go" disabled={ids.length === 0} onclick={() => { player.play({ kind: "playlist", id }, ids, player.shuffled ? undefined : 0); }}>
          <Icon name="play" fill />Play
        </button>
        <button type="button" class="quiet" disabled={ids.length === 0} onclick={() => { player.shuffle({ kind: "playlist", id }, ids); }}>
          <Icon name="shuffle" />Shuffle
        </button>
        {#if rules !== undefined && rules !== null && p.access === "owner"}<button type="button" class="quiet" aria-pressed={ruling.open === id} onclick={() => { ruling.open = ruling.open === id ? undefined : id; }}><Icon name="settings" />Rules</button>{/if}
        <Fetch title={p.name} pin={{ kind: "playlist", id }} songs={tracks.map((t) => t.recording)} missing={ownable(tracks).length} start={(format) => download(ownable(tracks), format)} />
        <button type="button" class="round" aria-label="More about {p.name}" onclick={(e) => { openMenu(e, { kind: "playlist", playlist: p }); }}><Icon name="more" /></button>
      {/snippet}
      {#snippet views()}{#if rows.length > 1}<SortBy view={{ playlist: id }} />{/if}{/snippet}
    </PageHead>
    {#if sharing.open === id}<Sharing {id} name={p.name} {members} close={() => { sharing.open = undefined; }} />{/if}
    {#if keeping.open === id}<OnListenBrainz {id} name={p.name} {there} close={() => { keeping.open = undefined; }} />{/if}
    {#if ruling.open === id && rules !== undefined && rules !== null}<Rules {id} {rules} close={() => { ruling.open = undefined; }} />{/if}
    {#if rows.length >= LONG || part || doubts.length > 0 || (mine && rows.length > 1 && !sorts.usual({ playlist: id }))}
      <div class="order">
        {#if rows.length >= LONG || finding}<FindBox bind:words what="this playlist" />{/if}
        {#each doubts as d (d.cause)}
          <button type="button" class="quiet" aria-pressed={only === d.cause} title="Show only these" onclick={() => { sifted = only === d.cause ? undefined : { of: id, why: d.cause }; }}>
            {#if only === d.cause}<Icon name="check" />{/if}{d.songs} {CAUSES[d.cause].all}
          </button>
        {/each}
        {#if mine && !sorts.usual({ playlist: id })}<button type="button" class="quiet" onclick={() => { notices.attempt(save(rows)); }}>Save this order</button>{/if}
      </div>
    {/if}
    <div {@attach songDrop((t) => { notices.attempt(add(p, t)); }, mine)} {@attach mine ? pasting(p) : undefined}>
    {#if entries.length === 0}
      <p class="soft empty">{#if p.kind === "smart"}No song meets its rules now.{:else if p.kind === "external"}Nothing in it.{:else}Nothing in it yet. Add songs from their menu (“Add to a playlist…”)<span class="drag">, or drag them onto this list in the side bar</span>.{/if}</p>
    {:else if found.length === 0 && finding}
      <p class="soft empty">No song in it has those words.</p>
    {:else}
      <SongTable
        tracks={found.map((r) => shown(r, rows, mine))}
        columns={["cover", "album", "year", "format"]}
        play={(i) => { playFrom(rows, part ? rows.findIndex((r) => r === found[i]) : i); }}
        place={(picked) => placeOf(p, found, picked, ordered)}
        {...ordered ? {
          move: (picked: readonly number[], to: number) => { moveTo(entries, rows, picked, to); },
          insert: (t: readonly Track[], to: number) => { notices.attempt(add(p, t, rows[to]?.entry.id ?? null)); },
        } : {}}
        doubt={(i) => doubt(found, i, mine)}
      />
    {/if}
    </div>
    {#if asking !== undefined}<Match {id} entry={asking.entry} found={asking.found} {mine} close={() => { asking = undefined; }} />{/if}
  {/snippet}
</Load>

<style>
  .soft {
    color: var(--ink-soft);
  }
  .covers {
    display: contents;
  }
  .order {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    padding: 0 28px 12px;
  }
  @media (max-width: 720px) {
    .order {
      padding: 0 18px 10px;
    }
  }
  .empty {
    padding: 8px 28px;
  }
  @media (max-width: 720px) {
    .drag {
      display: none;
    }
  }
</style>
