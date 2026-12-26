<script lang="ts">
  // Tags written into many files, picked here (PickFiles) or as songs in any list: what the library knows; or the same
  // values for all, where a field left empty stays as it is in each file and one ticked "empty it" goes; or a table of
  // each file's own (EachTags). What would change is shown first (WriteTags).
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count } from "../../format";
  import { tagging, type FilesOf } from "../../tagging.svelte";
  import { MANY, valuesOf, type Each, type Tag } from "../../tagTable";
  import { words } from "../../tidy";
  import Load from "../Load.svelte";
  import EachTags from "./EachTags.svelte";
  import PickFiles from "./PickFiles.svelte";
  import WriteTags from "./WriteTags.svelte";

  const SHOWN: readonly Tag[] = ["album", "album_artist", "artist", "date", "genre", "disc_number"];
  const MORE: readonly Tag[] = ["composer", "lyricist", "producer", "remixer", "conductor", "original_date", "label", "catalog_number", "release_type", "disc_subtitle", "media", "language", "grouping", "mood", "comment", "compilation"];
  const COLUMNS: readonly Tag[] = ["disc_number", "track_number", "title", "artist", "album", "album_artist", "date", "genre"];
  const HINTS: Partial<Record<Tag, string>> = { date: "2007-10-29, or only 2007", original_date: "2007-10-29, or only 2007", compilation: "1 for yes" };

  const values = new SvelteMap<Tag, string>();
  const emptied = new SvelteSet<Tag>();
  const typed = $derived.by((): Schemas["TagSet"][] | undefined => {
    const out = [...SHOWN, ...MORE].flatMap((field): Schemas["TagSet"][] => {
      if (emptied.has(field)) return [{ field, values: [] }];
      const text = values.get(field)?.trim() ?? "";
      if (text === "") return [];
      return [{ field, values: valuesOf(field, text) }];
    });
    return out.length === 0 ? undefined : out;
  });

  type Way = "known" | "same" | "each";
  const WAYS: readonly [Way, string][] = [["known", "What chorus knows"], ["same", "The same into all"], ["each", "Each file its own"]];
  let way: Way = $state("known");
  /** What is typed in the table, kept while the changes are looked at. */
  const cells = new SvelteMap<string, string>();
  let each: Each[] = $state.raw([]);
  const read = async (of: FilesOf, also: readonly FilesOf[]): Promise<Schemas["FileTagsDto"][]> => must(await api.POST("/api/file-tags", { body: { of, also: [...also], fields: [...COLUMNS] } }));
</script>

{#snippet field(tag: Tag)}
  <div class="one">
    <label><small>{words(tag)}</small>
      <input class="field" value={values.get(tag) ?? ""} disabled={emptied.has(tag)} placeholder={HINTS[tag] ?? (MANY.has(tag) ? "One; another" : "Stays as it is")} oninput={(e) => { values.set(tag, e.currentTarget.value); }} /></label>
    <label class="choice"><input type="checkbox" checked={emptied.has(tag)} onchange={(e) => { if (e.currentTarget.checked) emptied.add(tag); else emptied.delete(tag); }} />Empty it</label>
  </div>
{/snippet}

{#if tagging.picked === undefined}
  <PickFiles />
{:else}
  {@const [first, ...others] = tagging.picked.of}
  <div class="which"><p>{tagging.picked.says}</p>
    <button type="button" class="quiet small" onclick={() => { tagging.clear(); cells.clear(); each = []; }}>Choose other files</button></div>
  <div class="segments" role="group" aria-label="What to write">
    {#each WAYS as [to, name] (to)}<button type="button" aria-pressed={way === to} onclick={() => { way = to; }}>{name}</button>{/each}
  </div>
  {#key [tagging.picked, way]}
    {#if way === "known"}
      <p>Writes the names, numbers and dates chorus shows into the files, your corrections included. What it doesn’t know stays as it is.</p>
      <WriteTags of={first} also={others} />
    {:else}
    <WriteTags of={first} also={others} typed={way === "each" ? (each.length === 0 ? undefined : { each }) : typed === undefined ? undefined : { set: typed }}>
      {#snippet form()}
        {#if way === "each"}
          <p>What the files say now. Change what is wrong, or paste a list down a column; an empty cell takes the tag out of the file.</p>
          <Load load={() => read(first, others)} waiting="Reading the files…">
            {#snippet children(files)}
              <p>{count(files.length, "file")}.</p>
              <EachTags {files} tags={COLUMNS} typed={cells} onedit={(now) => { each = now; }} />
            {/snippet}
          </Load>
        {:else}
        <p>What you leave empty stays as it is in each file. This changes the files; an album’s or artist’s name in chorus is corrected on its own page.</p>
        <div class="fields">{#each SHOWN as t (t)}{@render field(t)}{/each}</div>
        <details>
          <summary>More tags</summary>
          <div class="fields">{#each MORE as t (t)}{@render field(t)}{/each}</div>
        </details>
        {/if}
      {/snippet}
    </WriteTags>
    {/if}
  {/key}
{/if}

<style>
  .which {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 16px;
  }
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: 24px 22px;
  }
  .one > label:first-child {
    display: grid;
    gap: 7px;
  }
  .segments {
    width: fit-content;
    max-width: 100%;
    margin-block: 4px 14px;
  }
  summary {
    cursor: pointer;
    padding: 8px 0;
  }
</style>
