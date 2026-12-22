<script lang="ts">
  // The other editions of an album, and what is printed on this one.
  import type { Schemas } from "../api/client";
  import { group } from "../data";
  import { count } from "../format";
  import { href } from "../router.svelte";
  import Load from "./Load.svelte";
  type Edition = Schemas["EditionDto"];
  const { edition }: { edition: Edition } = $props();

  const FORMATS: Record<Schemas["MediumFormat"], string> = {
    cd: "CD", vinyl: "Vinyl", digital: "Digital", bluray: "Blu-ray", dvd: "DVD", cassette: "Cassette", other: "Other",
  };
  const formats = (e: Edition): string => [...new Set(e.formats.map((f) => FORMATS[f]))].join(", ");
  const facts = $derived(
    [
      ["Released", (edition.date ?? "").length > 4 ? edition.date : undefined],
      ["Country", edition.country],
      ["Format", formats(edition)],
      ["Barcode", edition.barcode],
    ].filter((f): f is [string, string] => typeof f[1] === "string" && f[1] !== ""),
  );
  const line = (e: Edition): string =>
    [e.disambiguation, e.date, e.country, formats(e), count(e.rank.tracks, "song"), e.rank.owned_lossless ? "lossless" : ""]
      .filter((x) => typeof x === "string" && x !== "")
      .join(" · ");
</script>

{#if facts.length > 0}
  <dl>{#each facts as [name, value] (name)}<div><dt>{name}</dt><dd>{value}</dd></div>{/each}</dl>
{/if}
<Load load={() => group(edition.group)}>
  {#snippet children({ editions })}
    {#if editions.length > 1}
      <section>
        <h2>Editions <small>{count(editions.length, "edition")} of this album</small></h2>
        <ul>
          {#each editions as e (e.id)}
            <li><a href={href({ page: "album", id: e.id })} aria-current={e.id === edition.id ? "page" : undefined}><b class="cut">{e.title}</b><small class="cut">{line(e)}</small></a></li>
          {/each}
        </ul>
      </section>
    {/if}
  {/snippet}
</Load>

<style>
  dl {
    display: flex;
    flex-wrap: wrap;
    gap: 12px 34px;
    margin: 4px 28px 18px;
    padding: 16px 20px;
    border-radius: var(--radius-panel);
    background: var(--panel);
  }
  dt {
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  section {
    padding: 8px 28px 18px;
  }
  ul {
    margin: 8px -10px 0;
  }
  a {
    display: grid;
    padding: 8px 10px;
    border-radius: var(--radius-control);
  }
  a:hover {
    background: var(--hover);
  }
  [aria-current] {
    background: color-mix(in oklab, var(--accent) 14%, transparent);
  }
  @media (max-width: 720px) {
    dl {
      margin-inline: 18px;
    }
    section {
      padding-inline: 18px;
    }
  }
</style>
