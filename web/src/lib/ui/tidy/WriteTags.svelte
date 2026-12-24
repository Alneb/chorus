<script lang="ts">
  // What the library says, written into the files' own tags: first what would change, then, when the
  // person says so, the writing, and taking it back.
  import type { Snippet } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { words, type Ref } from "../../tidy";
  import { Plan } from "./plan.svelte";
  import PlanActs from "./PlanActs.svelte";
  type File = Schemas["TagWriteFileDto"];
  interface Props {
    of: Ref;
    /** More of them, in the same go. */
    also?: readonly Ref[];
    /** Values typed for all of them or for each file, instead of what the library says; none yet: `undefined`. */
    typed?: Pick<Schemas["TagWriteIn"], "set" | "each"> | undefined;
    /** Where they are typed. */
    form?: Snippet;
  }
  const { of, also = [], typed, form }: Props = $props();

  type Tag = NonNullable<Schemas["TagWriteIn"]["fields"]>[number];
  /** What is written unless another choice is made: the server's own list. */
  const USUAL: readonly Tag[] = ["title", "artist", "album", "album_artist", "track_number", "disc_number", "date"];
  /** What the library may know besides. */
  const MORE: readonly Tag[] = ["genre", "cover", "original_date", "artists", "disc_subtitle", "label", "catalog_number", "media", "release_type", "release_status", "release_country", "barcode", "isrc", "composer", "lyricist", "producer", "arranger", "engineer", "mixer", "dj_mixer", "remixer", "conductor", "track_gain", "track_peak", "album_gain", "album_peak", "recording_mbid", "release_mbid", "release_group_mbid", "artist_mbids", "album_artist_mbids", "chorus_recording"];
  const NAMES: Partial<Record<Tag, string>> = { cover: "The album’s cover", artists: "Each artist", catalog_number: "Catalogue number", isrc: "ISRC", mixer: "Mixing engineer", dj_mixer: "DJ who mixed it", track_gain: "Loudness of the song", track_peak: "Loudest moment of the song", album_gain: "Loudness of the album", album_peak: "Loudest moment of the album", recording_mbid: "MusicBrainz song", release_mbid: "MusicBrainz edition", release_group_mbid: "MusicBrainz album", artist_mbids: "MusicBrainz artists", album_artist_mbids: "MusicBrainz album artists", chorus_recording: "chorus’s own id" };
  const tag = (t: Tag): string => NAMES[t] ?? words(t);
  const chosen = new SvelteSet<Tag>(USUAL);
  /** The album's cover goes over a picture that a file has, too. */
  let replacing = $state(false);

  const plan = new Plan<File>({
    page: async (id, _, after) => {
      const got = must(await api.GET("/api/tag-writes/{id}", { params: { path: { id }, query: after === undefined ? {} : { after } } }));
      return { work: got.write, files: got.files, next: got.next };
    },
    apply: async (w) => must(await api.POST("/api/tag-writes/{id}/apply", { params: { path: { id: w.id } }, body: { plan_hash: w.plan_hash } })),
    undo: async (w) => must(await api.POST("/api/tag-writes/{id}/undo", { params: { path: { id: w.id } } })),
  });

  const told = $derived(plan.files.filter((f) => f.state !== "unchanged"));
  const name = (path: string): string => path.slice(path.lastIndexOf("/") + 1);
  type Change = File["changes"][number];
  /** One side of a change. A picture is known by its hash, which says nothing to a person. */
  const value = (c: Change, side: "before" | "after"): string => {
    if (c[side].length === 0) return "nothing";
    if (c.field !== "cover") return c[side].join("; ");
    const swap = c.before.length > 0 && c.after.length > 0;
    const back = typeof plan.work?.undoes === "string";
    return swap && (side === "before") !== back ? "the file’s own" : "the album’s cover";
  };

  const look = (): Promise<void> => plan.look(async () => must(await api.POST("/api/tag-writes", { body: form === undefined ? { of, also: [...also], fields: [...chosen], replace_cover: replacing && chosen.has("cover") } : { of, also: [...also], ...(typed ?? { set: [] }) } })));
</script>

{#if plan.work === undefined && form !== undefined}
  {@render form()}
  <button type="button" class="go" disabled={plan.looking || typed === undefined} onclick={() => { notices.attempt(look()); }}>{plan.looking ? "Reading the files…" : "See what would change"}</button>
{:else if plan.work === undefined}
  <p>You see every change first, and can take it back.</p>
  <details>
    <summary>Which tags</summary>
    <div class="tags">
      {#each [...USUAL, ...MORE] as t (t)}
        <label class="choice"><input type="checkbox" checked={chosen.has(t)} onchange={(e) => { if (e.currentTarget.checked) chosen.add(t); else chosen.delete(t); }} />{tag(t)}</label>
        {#if t === "cover" && chosen.has(t)}<label class="choice"><input type="checkbox" bind:checked={replacing} />Also over a picture the file has</label>{/if}
      {/each}
    </div>
  </details>
  <button type="button" class="quiet" disabled={plan.looking || chosen.size === 0} onclick={() => { notices.attempt(look()); }}>{plan.looking ? "Reading the files…" : "See what would change"}</button>
{:else}
  {@const w = plan.work}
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
          {#each f.changes as c (c.field)}<small>{c.field === "cover" ? "Picture" : tag(c.field)}: <s>{value(c, "before")}</s> → <b>{value(c, "after")}</b></small>{/each}</span></li>
      {/each}
    </ul>
  {/if}
  <PlanActs {plan} go="Write into {count(w.planned, "file")}" back="Take it back" />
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
  .tags {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  }
</style>
