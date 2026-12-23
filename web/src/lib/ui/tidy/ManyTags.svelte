<script lang="ts">
  // The same values written into the files of many songs: a field left empty stays as it is in each
  // file, one ticked "empty it" goes. What would change is shown first (WriteTags).
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import type { Schemas } from "../../api/client";
  import { count } from "../../format";
  import { tagging } from "../../tagging.svelte";
  import { words, type Ref } from "../../tidy";
  import WriteTags from "./WriteTags.svelte";
  type Tag = Schemas["TagField"];

  const SHOWN: readonly Tag[] = ["album", "album_artist", "artist", "date", "genre", "disc_number"];
  const MORE: readonly Tag[] = ["composer", "original_date", "label", "catalog_number", "release_type", "disc_subtitle", "media", "language", "grouping", "mood", "comment", "compilation"];
  /** Several values, typed with a semicolon between them. */
  const MANY: ReadonlySet<Tag> = new Set<Tag>(["genre", "composer", "label", "catalog_number", "release_type"]);
  const HINTS: Partial<Record<Tag, string>> = { date: "2007-10-29, or only 2007", original_date: "2007-10-29, or only 2007", compilation: "1 for yes" };

  const values = new SvelteMap<Tag, string>();
  const emptied = new SvelteSet<Tag>();
  const typed = $derived.by((): Schemas["TagSet"][] | undefined => {
    const out = [...SHOWN, ...MORE].flatMap((field): Schemas["TagSet"][] => {
      if (emptied.has(field)) return [{ field, values: [] }];
      const text = values.get(field)?.trim() ?? "";
      if (text === "") return [];
      return [{ field, values: MANY.has(field) ? text.split(";").map((v) => v.trim()).filter((v) => v !== "") : [text] }];
    });
    return out.length === 0 ? undefined : out;
  });

  const refs = $derived([...new Set(tagging.songs.map((t) => t.recording))].map((id): Ref => ({ kind: "recording", id })));
</script>

{#snippet field(tag: Tag)}
  <div class="one">
    <label><small>{words(tag)}</small>
      <input class="field" value={values.get(tag) ?? ""} disabled={emptied.has(tag)} placeholder={HINTS[tag] ?? (MANY.has(tag) ? "One; another" : "Stays as it is")} oninput={(e) => { values.set(tag, e.currentTarget.value); }} /></label>
    <label class="choice"><input type="checkbox" checked={emptied.has(tag)} onchange={(e) => { if (e.currentTarget.checked) emptied.add(tag); else emptied.delete(tag); }} />Empty it</label>
  </div>
{/snippet}

{#if refs[0] === undefined}
  <p>Pick songs in any list, open their menu and choose “Edit the tags in the files”. They come here, and you give them all the same album, year, genre and so on.</p>
{:else}
  {@const [first, ...others] = refs}
  <p>{count(refs.length, "song")}: {tagging.songs.slice(0, 3).map((t) => t.title).join(", ")}{tagging.songs.length > 3 ? "…" : ""}</p>
  {#key tagging.songs}
    <WriteTags of={first} also={others} {typed}>
      {#snippet form()}
        <p>What you leave empty stays as it is in each file. This changes the files; an album’s or artist’s name in chorus is corrected on its own page.</p>
        <div class="fields">{#each SHOWN as t (t)}{@render field(t)}{/each}</div>
        <details>
          <summary>More tags</summary>
          <div class="fields">{#each MORE as t (t)}{@render field(t)}{/each}</div>
        </details>
      {/snippet}
    </WriteTags>
  {/key}
  <button type="button" class="quiet small" onclick={() => { tagging.songs = []; }}>Choose other songs</button>
{/if}

<style>
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: 24px 22px;
  }
  .one > label:first-child {
    display: grid;
    gap: 7px;
  }
  summary {
    cursor: pointer;
    padding: 8px 0;
  }
</style>
