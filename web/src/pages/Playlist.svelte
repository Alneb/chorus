<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import type { Place } from "../lib/actions/model";
  import { playlist, type Entry, type Playlist, type Track } from "../lib/data";
  import { count, span } from "../lib/format";
  import { clip } from "../lib/clip.svelte";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { add, arrange, editable, find, match, move } from "../lib/playlists";
  import { openMenu } from "../lib/ui/actions";
  import { download, ownable } from "../lib/downloads";
  import Fetch from "../lib/ui/Fetch.svelte";
  import FindBox, { LONG } from "../lib/ui/FindBox.svelte";
  import { songDrop } from "../lib/ui/drag.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import { ruling, sharing } from "../lib/ui/sharing.svelte";
  import Rules from "../lib/ui/Rules.svelte";
  import KeepHere from "../lib/ui/KeepHere.svelte";
  import Load from "../lib/ui/Load.svelte";
  import Match from "../lib/ui/Match.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Quad from "../lib/ui/Quad.svelte";
  import Sharing from "../lib/ui/Sharing.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import { songKeys, sorts } from "../lib/ui/sorting.svelte";
  import { standing } from "../lib/standing.svelte";
  import { hasWords } from "../lib/search";
  import { OWN } from "../lib/view";
  import { chooseGuess, guessed, trackOf, unasked } from "../lib/song";
  const { id }: { id: Schemas["PlaylistUid"] } = $props();
  let words = $state("");
  const finding = $derived(words.trim() !== "");

  let room = $state(50);

  // Asked again after each change, with the old list on screen until the new one is there.
  const load = $derived.by(() => {
    void changes.playlists;
    return async () => {
      const got = await playlist(id);
      notices.attempt(lookUp(got.entries));
      return got;
    };
  });

  interface Row { entry: Entry; track: Track }

  /** What plays an entry: its song, sure or the best guess (`track` from a server before `song`). */
  const playing = (e: Entry): Track | undefined => trackOf(e.song) ?? e.track ?? undefined;

  /** The songs that play, in the order chosen; they play in the order shown. A best guess is a song
   *  like the others, with its “?”. */
  function here(entries: readonly Entry[]): Row[] {
    const held = entries.flatMap((entry) => {
      const track = playing(entry);
      return track === undefined ? [] : [{ entry, track }];
    });
    return sorts.arrange({ playlist: id }, held, ({ track, entry }) => ({ ...songKeys(track), added: entry.added_at }));
  }

  /** The “?” of a row that is the best guess; the answer is kept when the list is one's own. */
  function doubt(rows: readonly Row[], i: number, mine: boolean): ((e: MouseEvent) => void) | undefined {
    const s = rows[i]?.entry.song;
    const entry = rows[i]?.entry;
    if (!guessed(s) || entry === undefined || !mine || standing.guest) return undefined;
    return (e) => { chooseGuess(e, s, (t) => match(id, entry.id, t.recording)); };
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

  /** What isn't found yet goes last; then the list is looked at in its own order, which is this one. */
  async function save(rows: readonly Row[], missing: readonly Entry[]): Promise<void> {
    await arrange(id, [...rows.map((r) => r.entry), ...missing].map((e) => e.id));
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
  {#snippet children({ playlist: p, entries, members, rules })}
    {@const rows = placed?.of === entries ? placed.rows : here(entries)}
    {@const tracks = rows.map((r) => r.track)}
    {@const mine = editable(p)}
    {@const found = finding ? rows.filter((r) => hasWords(words, r.track)) : rows}
    {@const ordered = mine && !finding && sorts.usual({ playlist: id })}
    {@const ids = tracks.map((t) => t.id)}
    {@const missing = entries.filter((e) => playing(e) === undefined)}
    <PageHead title={p.name}>
      {#snippet picture()}<span class="covers"><Quad {tracks} name={p.name} size={216} /></span>{/snippet}
      <p class="soft">
        {count(entries.length, "song")} · {span(tracks.reduce((s, t) => s + (t.duration_ms ?? 0), 0))}{p.access === "owner" ? "" : ` · by ${p.owner}`}{members.length === 0 ? "" : ` · shared with ${count(members.length, "person", "people")}`}
      </p>
      {#snippet acts()}
        <button type="button" class="go" disabled={ids.length === 0} onclick={() => { player.play({ kind: "playlist", id }, ids, player.shuffled ? undefined : 0); }}>
          <Icon name="play" fill />Play
        </button>
        <button type="button" class="quiet" disabled={ids.length === 0} onclick={() => { player.shuffle({ kind: "playlist", id }, ids); }}>
          <Icon name="shuffle" />Shuffle
        </button>
        {#if rules !== undefined && rules !== null && p.access === "owner"}<button type="button" class="quiet" aria-pressed={ruling.open === id} onclick={() => { ruling.open = ruling.open === id ? undefined : id; }}><Icon name="settings" />Rules</button>{/if}
        <KeepHere kind="playlist" {id} title={p.name} />
        <Fetch title={p.name} songs={tracks.map((t) => t.recording)} missing={ownable(tracks).length} start={(format) => download(ownable(tracks), format)} />
        <button type="button" class="round" aria-label="More about {p.name}" onclick={(e) => { openMenu(e, { kind: "playlist", playlist: p }); }}><Icon name="more" /></button>
      {/snippet}
      {#snippet views()}{#if rows.length > 1}<SortBy view={{ playlist: id }} />{/if}{/snippet}
    </PageHead>
    {#if sharing.open === id}<Sharing {id} name={p.name} {members} close={() => { sharing.open = undefined; }} />{/if}
    {#if ruling.open === id && rules !== undefined && rules !== null}<Rules {id} {rules} close={() => { ruling.open = undefined; }} />{/if}
    {#if rows.length >= LONG || finding || (mine && rows.length > 1 && !sorts.usual({ playlist: id }))}
      <div class="order">
        {#if rows.length >= LONG || finding}<FindBox bind:words what="this playlist" />{/if}
        {#if mine && !sorts.usual({ playlist: id })}<button type="button" class="quiet" onclick={() => { notices.attempt(save(rows, missing)); }}>Save this order</button>{/if}
      </div>
    {/if}
    <div {@attach songDrop((t) => { notices.attempt(add(p, t)); }, mine)} {@attach mine ? pasting(p) : undefined}>
    {#if entries.length === 0}
      <p class="soft empty">{#if p.kind === "smart"}No song meets its rules now.{:else}Nothing in it yet. Add songs from their menu (“Add to a playlist…”), or drag them onto this list in the side bar.{/if}</p>
    {:else if found.length === 0 && finding}
      <p class="soft empty">No song in it has those words.</p>
    {:else}
      <SongTable
        tracks={finding ? found.map((r) => r.track) : tracks}
        columns={["cover", "album", "year", "format"]}
        play={(i) => { player.play({ kind: "playlist", id }, ids, finding ? rows.findIndex((r) => r === found[i]) : i); }}
        place={(picked) => placeOf(p, found, picked, ordered)}
        {...ordered ? {
          move: (picked: readonly number[], to: number) => { moveTo(entries, rows, picked, to); },
          insert: (t: readonly Track[], to: number) => { notices.attempt(add(p, t, rows[to]?.entry.id ?? null)); },
        } : {}}
        doubt={(i) => doubt(found, i, mine)}
      />
    {/if}
    </div>
    {#if missing.length > 0}
      <section>
        <ul>
          {#each missing.slice(0, room) as e (e.id)}<Match {id} entry={e} {mine} />{/each}
        </ul>
        {#if missing.length > room}<button type="button" class="quiet" onclick={() => { room += 100; }}>Show more</button>{/if}
      </section>
    {/if}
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
  section {
    padding: 8px 28px 28px;
  }
  section .quiet {
    margin-top: 14px;
  }
</style>
