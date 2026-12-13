<script lang="ts">
  import { api, type Schemas } from "../lib/api/client";
  import { marks } from "../lib/marks.svelte";
  import { must, playlist, playlists, type Entry, type Playlist, type Track } from "../lib/data";
  import { count, span } from "../lib/format";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { copy, editable, edits, erase, folderPath, move, newFolder, putIn, remove, rename, told, undo } from "../lib/playlists";
  import { router } from "../lib/router.svelte";
  import { ask } from "../lib/ui/ask.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import { menu, type Item } from "../lib/ui/menu.svelte";
  import KeepHere from "../lib/ui/KeepHere.svelte";
  import Load from "../lib/ui/Load.svelte";
  import Match from "../lib/ui/Match.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Quad from "../lib/ui/Quad.svelte";
  import Sharing from "../lib/ui/Sharing.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import { arranged, OWN, trackKeys, type Choice } from "../lib/view";
  const { id }: { id: Schemas["PlaylistUid"] } = $props();

  let choice: Choice = $state.raw(OWN);
  let sharing = $state(false);
  let room = $state(50);

  // Asked again after each change, with the old list on screen until the new one is there.
  const load = $derived.by(() => {
    void changes.playlists;
    return () => playlist(id);
  });

  interface Row { entry: Entry; track: Track }

  /** The songs the library has, in the order chosen; they play in the order shown. */
  function here(entries: readonly Entry[], by: Choice): Row[] {
    const held = entries.flatMap((entry) => (entry.track ? [{ entry, track: entry.track }] : []));
    return arranged(held, ({ track, entry }) => ({ ...trackKeys(track), added: entry.added_at }), by);
  }

  const moveTo = (rows: readonly Row[], from: number, to: number): void => {
    const row = rows[from];
    if (row !== undefined) notices.attempt(move(id, row.entry.id, rows[to]?.entry.id ?? null));
  };

  /** What a song's menu gains in a list of one's own. Moving only means something in the list's order. */
  function rowItems(rows: readonly Row[], i: number, ordered: boolean): Item[] {
    const row = rows[i];
    if (row === undefined) return [];
    return [
      ...(ordered && i > 0 ? [{ label: "Move up", icon: "up", act: () => { moveTo(rows, i, i - 1); } } satisfies Item] : []),
      ...(ordered && i < rows.length - 1 ? [{ label: "Move down", icon: "down", act: () => { moveTo(rows, i, i + 2); } } satisfies Item] : []),
      { label: "Remove from this playlist", icon: "close", act: () => { notices.attempt(remove(id, [row.entry.id])); } },
    ];
  }

  async function askName(p: Playlist): Promise<void> {
    const name = await ask.name({ title: "Rename playlist", action: "Rename", name: p.name });
    if (name !== undefined && name !== p.name) await rename(id, name);
  }

  async function askCopy(p: Playlist): Promise<void> {
    const name = await ask.name({ title: "Save a copy", action: "Save", name: `${p.name} (copy)` });
    if (name !== undefined) router.go({ page: "playlist", id: (await copy(id, name)).id });
  }

  /** Every song of the list becomes a like (the owner, 2026-12-13: their all-time hits "should be likes"). */
  async function askLikeAll(p: Playlist): Promise<void> {
    const text = "Songs not in the library are liked by title and artist, and found when they arrive. The likes stay in chorus: they aren't sent to ListenBrainz or Last.fm.";
    if (!(await ask.sure({ title: `Like every song of “${p.name}”?`, text, action: "Like them all" }))) return;
    const done = must(await api.POST("/api/playlists/{id}/like-all", { params: { path: { id } }, body: { forward: false } }));
    await marks.load();
    notices.say([count(done.liked, "song") + " liked", done.kept > 0 ? `${done.kept.toLocaleString()} already were` : "", done.skipped > 0 ? `${done.skipped.toLocaleString()} without a name to go by` : ""].filter((x) => x !== "").join(", "));
  }

  async function askErase(p: Playlist): Promise<void> {
    const text = `“${p.name}” and its order are gone for good. The songs stay in your library.`;
    if (!(await ask.sure({ title: "Delete this playlist?", text, action: "Delete" }))) return;
    // Away first: this page would ask for a list that is gone. Its `id` goes with it.
    router.go({ page: "playlists" });
    await erase(p.id);
  }

  async function chooseUndo(e: MouseEvent): Promise<void> {
    const done = (await edits(id)).slice(0, 10);
    if (done.length === 0) notices.say("Nothing to undo in this playlist.");
    else menu.open(e, done.map((d) => ({ label: told(d), icon: "back", act: () => { notices.attempt(undo(id, d.id)); } })));
  }

  async function intoNew(): Promise<void> {
    const name = await ask.name({ title: "New folder", action: "Create", name: "My folder" });
    if (name !== undefined) await putIn(id, (await newFolder(name)).id);
  }

  async function chooseFolder(e: MouseEvent, p: Playlist): Promise<void> {
    const { folders } = await playlists();
    const here = p.folder ?? null;
    menu.open(e, [
      { label: "New folder…", icon: "plus", act: () => { notices.attempt(intoNew()); } },
      { label: "No folder", checked: here === null, act: () => { notices.attempt(putIn(id, null)); } },
      ...folders.map((f): Item => ({ label: folderPath(folders, f.id), checked: f.id === here, act: () => { notices.attempt(putIn(id, f.id)); } })),
    ]);
  }

  function more(e: MouseEvent, p: Playlist): void {
    menu.open(e, [
      ...(p.access === "owner" ? [{ label: "Rename…", icon: "edit", act: () => { notices.attempt(askName(p)); } } satisfies Item,
        { label: "Share…", icon: "artists", act: () => { sharing = true; } } satisfies Item,
        { label: "Put in a folder…", icon: "albums", act: () => { notices.attempt(chooseFolder(e, p)); } } satisfies Item] : []),
      { label: "Save a copy…", icon: "plus", act: () => { notices.attempt(askCopy(p)); } },
      { label: "Like every song…", icon: "heart", act: () => { notices.attempt(askLikeAll(p)); } },
      ...(editable(p) ? [{ label: "Undo a change…", icon: "back", act: () => { notices.attempt(chooseUndo(e)); } } satisfies Item] : []),
      ...(p.access === "owner" ? [{ label: "Delete…", icon: "trash", act: () => { notices.attempt(askErase(p)); } } satisfies Item] : []),
    ]);
  }
</script>

<Load {load}>
  {#snippet children({ playlist: p, entries, members })}
    {@const rows = here(entries, choice)}
    {@const tracks = rows.map((r) => r.track)}
    {@const mine = editable(p)}
    {@const ordered = mine && choice.by === "own" && !choice.reversed}
    {@const ids = tracks.map((t) => t.id)}
    {@const missing = entries.filter((e) => !e.track)}
    <PageHead title={p.name}>
      {#snippet picture()}<Quad {tracks} name={p.name} size={216} />{/snippet}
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
        <KeepHere kind="playlist" {id} title={p.name} />
        <SortBy list="playlist" {choice} change={(c) => { choice = c; }} />
        <button type="button" class="round" aria-label="More about {p.name}" onclick={(e) => { more(e, p); }}><Icon name="more" /></button>
      {/snippet}
    </PageHead>
    {#if sharing}<Sharing {id} name={p.name} {members} close={() => { sharing = false; }} />{/if}
    {#if entries.length === 0}
      <p class="soft empty">Nothing in it yet. Add songs from their menu: “Add to a playlist…”.</p>
    {:else}
      <SongTable
        {tracks}
        columns={["cover", "album", "year", "format"]}
        play={(i) => { player.play({ kind: "playlist", id }, ids, i); }}
        {...mine ? { extra: (i: number) => rowItems(rows, i, ordered) } : {}}
        {...ordered ? { move: (from: number, to: number) => { moveTo(rows, from, to); } } : {}}
      />
    {/if}
    {#if missing.length > 0}
      <section>
        <h2>Not in your library <small>{count(missing.length, "song")}</small></h2>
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
