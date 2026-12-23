<script lang="ts">
  // What the library says, written into the files' own tags: first what would change, then, when the
  // person says so, the writing, and taking it back.
  import { onDestroy, type Snippet } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { untilOver } from "../../follow";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { words, type Ref } from "../../tidy";
  type Write = Schemas["TagWriteDto"];
  type File = Schemas["TagWriteFileDto"];
  interface Props {
    of: Ref;
    /** More of them, in the same go. */
    also?: readonly Ref[];
    /** Values typed for all of them, instead of what the library says; none yet: `undefined`. */
    typed?: Schemas["TagSet"][] | undefined;
    /** Where they are typed. */
    form?: Snippet;
  }
  const { of, also = [], typed, form }: Props = $props();

  type Tag = NonNullable<Schemas["TagWriteIn"]["fields"]>[number];
  /** What is written unless another choice is made: the server's own list. */
  const USUAL: readonly Tag[] = ["title", "artist", "album", "album_artist", "track_number", "disc_number", "date"];
  /** What the library may know besides. */
  const MORE: readonly Tag[] = ["genre", "original_date", "artists", "disc_subtitle", "media", "release_type", "release_status", "release_country", "barcode", "isrc", "recording_mbid", "release_mbid", "release_group_mbid", "artist_mbids", "album_artist_mbids", "chorus_recording"];
  const NAMES: Partial<Record<Tag, string>> = { artists: "Each artist", isrc: "ISRC", recording_mbid: "MusicBrainz song", release_mbid: "MusicBrainz edition", release_group_mbid: "MusicBrainz album", artist_mbids: "MusicBrainz artists", album_artist_mbids: "MusicBrainz album artists", chorus_recording: "chorus’s own id" };
  const tag = (t: Tag): string => NAMES[t] ?? words(t);
  const chosen = new SvelteSet<Tag>(USUAL);

  let write: Write | undefined = $state.raw();
  let files: File[] = $state.raw([]);
  let next: number | null | undefined = $state();
  let looking = $state(false);
  let gone = false;
  onDestroy(() => { gone = true; });

  const told = $derived(files.filter((f) => f.state !== "unchanged"));
  const name = (path: string): string => path.slice(path.lastIndexOf("/") + 1);
  const value = (v: readonly string[]): string => (v.length === 0 ? "nothing" : v.join("; "));

  async function page(id: string, after?: number): Promise<void> {
    const got = must(await api.GET("/api/tag-writes/{id}", { params: { path: { id }, query: after === undefined ? {} : { after } } }));
    write = got.write;
    files = after === undefined ? got.files : [...files, ...got.files];
    next = got.next;
  }

  async function look(): Promise<void> {
    looking = true;
    try {
      await page(must(await api.POST("/api/tag-writes", { body: form === undefined ? { of, also: [...also], fields: [...chosen] } : { of, also: [...also], set: typed ?? [] } })).id);
    } finally {
      looking = false;
    }
  }

  /** Until it is over, or this page is left (the server goes on). */
  async function follow(it: Write): Promise<void> {
    write = it;
    if (it.state === "running") await untilOver(async () => { await page(it.id); return write?.state !== "running"; }, () => gone, 700);
  }

  const apply = async (w: Write): Promise<void> => { await follow(must(await api.POST("/api/tag-writes/{id}/apply", { params: { path: { id: w.id } }, body: { plan_hash: w.plan_hash } }))); };
  const undo = async (w: Write): Promise<void> => { await follow(must(await api.POST("/api/tag-writes/{id}/undo", { params: { path: { id: w.id } } }))); };
</script>

{#if write === undefined && form !== undefined}
  {@render form()}
  <button type="button" class="go" disabled={looking || typed === undefined} onclick={() => { notices.attempt(look()); }}>{looking ? "Reading the files…" : "See what would change"}</button>
{:else if write === undefined}
  <p>Your files keep the tags they have until you write these into them. You see every change first, and can take it back.</p>
  <details>
    <summary>Which tags</summary>
    <div class="tags">
      {#each [...USUAL, ...MORE] as t (t)}
        <label class="choice"><input type="checkbox" checked={chosen.has(t)} onchange={(e) => { if (e.currentTarget.checked) chosen.add(t); else chosen.delete(t); }} />{tag(t)}</label>
      {/each}
    </div>
  </details>
  <button type="button" class="quiet" disabled={looking || chosen.size === 0} onclick={() => { notices.attempt(look()); }}>{looking ? "Reading the files…" : "See what would change"}</button>
{:else}
  {@const w = write}
  <p role="status">
    {#if w.state === "running"}Writing: {w.done + w.failed} of {count(w.planned + w.done + w.failed, "file")}…
    {:else if w.state === "planned"}{w.planned === 0 ? (w.refused > 0 ? "Nothing can be written." : "Nothing to write: the files say it already.") : `${count(w.planned, "file")} would change. Nothing has been written yet.`}{w.refused > 0 ? ` ${count(w.refused, "file")} can’t be written; each says why.` : ""}{w.unchanged > 0 && w.planned > 0 ? ` ${count(w.unchanged, "file")} ${w.unchanged === 1 ? "says" : "say"} it already.` : ""}
    {:else}{w.state === "stopped" ? "chorus was stopped on the way. " : ""}{w.undoes === null || w.undoes === undefined ? "Written into" : "Taken back in"} {count(w.done, "file")}.{w.failed > 0 ? ` ${count(w.failed, "file")} stayed as ${w.failed === 1 ? "it was" : "they were"}.` : ""}{/if}
  </p>
  {#if told.length > 0}
    <ul>
      {#each told as f (f.path)}
        <li><span class="what"><span title={f.path}>{name(f.path)}</span>
          {#if f.note !== null && f.note !== undefined}<small class="note">Left alone: {f.note}</small>{/if}
          {#each f.changes as c (c.field)}<small>{tag(c.field)}: <s>{value(c.before)}</s> → <b>{value(c.after)}</b></small>{/each}</span></li>
      {/each}
    </ul>
  {/if}
  <div class="acts">
    {#if next !== null && next !== undefined}{@const after = next}<button type="button" class="quiet" onclick={() => { notices.attempt(page(w.id, after)); }}>Show more</button>{/if}
    {#if w.state === "planned" && w.planned > 0}<button type="button" class="go" onclick={() => { notices.attempt(apply(w)); }}>Write into {count(w.planned, "file")}</button>{/if}
    {#if (w.state === "done" || w.state === "stopped") && w.done > 0 && (w.undoes === null || w.undoes === undefined)}<button type="button" class="quiet" onclick={() => { notices.attempt(undo(w)); }}>Take it back</button>{/if}
    {#if w.state !== "running"}<button type="button" class="quiet" onclick={() => { write = undefined; files = []; }}>Close</button>{/if}
  </div>
{/if}

<style>
  .what {
    overflow-wrap: anywhere;
  }
  .note {
    color: var(--ink);
  }
  s {
    opacity: 0.7;
  }
  summary {
    cursor: pointer;
    padding: 8px 0;
  }
  .tags {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
