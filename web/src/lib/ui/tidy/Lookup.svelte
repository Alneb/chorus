<script lang="ts">
  // Ask a source for records that could be this thing. Nothing is linked until one is chosen.
  import { untrack } from "svelte";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { clock } from "../../format";
  import { notices } from "../../notices.svelte";
  import { source, type Ref } from "../../tidy";
  import Load from "../Load.svelte";
  import Discogs from "./Discogs.svelte";
  import SideBySide from "./SideBySide.svelte";
  type Source = Schemas["Source"];
  const { of, start, take }: { of: Ref; start: { title: string; artist: string }; take: (r: Schemas["RecordRefDto"]) => void } = $props();
  const CAN: Source[] = ["musicbrainz", "discogs", "itunes", "deezer", "acoustid"];

  let from: Source | undefined = $state();
  let title = $state(untrack(() => start.title));
  let artist = $state(untrack(() => start.artist));
  let found: Schemas["LookupOut"] | undefined = $state.raw();
  let asking = $state(false);
  /** The candidate whose songs are shown beside the edition's. */
  let beside: string | undefined = $state();

  const load = async (): Promise<Source[]> => {
    const on = must(await api.GET("/api/metadata/sources")).filter((s) => s.on).map((s) => s.source);
    const list = CAN.filter((s) => on.includes(s) && (s !== "acoustid" || of.kind === "recording") && (s !== "discogs" || of.kind !== "recording"));
    from = list[0];
    return list;
  };

  async function ask(s: Source): Promise<void> {
    asking = true;
    try {
      const body: Schemas["LookupIn"] = s === "acoustid" && of.kind === "recording"
        ? { source: s, recording: of.id }
        : { source: s, query: { kind: of.kind, title: of.kind === "artist" ? null : title, artist: of.kind === "artist" ? title : artist } };
      found = must(await api.POST("/api/metadata/lookup", { body }));
    } finally {
      asking = false;
    }
  }

  function told(f: Schemas["FactsDto"]): string {
    return [f.credit ?? f.artists.join(", "), f.release_title ?? "", f.date ?? "", f.track_count === null || f.track_count === undefined ? "" : `${String(f.track_count)} songs`, f.length_ms === null || f.length_ms === undefined ? "" : clock(f.length_ms)].filter((x) => x !== "").join(" · ");
  }
</script>

<Load {load}>
  {#snippet children(list)}
    {#if from === undefined}<p><small>No source to ask is turned on at this server.</small></p>{:else}
      {@const s = from}
      <form onsubmit={(e) => { e.preventDefault(); notices.attempt(ask(s)); }}>
        <select class="field" aria-label="Ask" bind:value={from}>{#each list as x (x)}<option value={x}>{source(x)}</option>{/each}</select>
        {#if s !== "acoustid"}
          <input class="field" aria-label={of.kind === "artist" ? "Name" : "Title"} bind:value={title} />
          {#if of.kind !== "artist"}<input class="field" aria-label="Artist" bind:value={artist} />{/if}
        {/if}
        <button type="submit" class="quiet" disabled={asking}>{asking ? "Asking…" : "Ask"}</button>
      </form>
      {#if found !== undefined}
        <ul>
          {#each found.candidates as c (c.record.record.external_id)}
            <li><span class="what"><b>{c.record.facts.title ?? c.record.facts.release_title ?? c.record.facts.artists.join(", ")}</b><small>{told(c.record.facts)}{#if typeof c.why === "string"} · {c.why}{/if}</small></span>
              {#if typeof c.record.url === "string"}<a class="quiet small" href={c.record.url} target="_blank" rel="noreferrer">See it</a>{/if}
              {#if of.kind === "release" && found.source !== "discogs"}<button type="button" class="quiet small" aria-expanded={beside === c.record.record.external_id} onclick={() => { beside = beside === c.record.record.external_id ? undefined : c.record.record.external_id; }}>Compare</button>{/if}
              <button type="button" class="quiet small" onclick={() => { take(c.record.record); }}>This one</button></li>
            {#if of.kind === "release" && beside === c.record.record.external_id}<li><div class="beside"><SideBySide release={of.id} records={[c.record.record]} /></div></li>{/if}
          {:else}<li><small>{source(found.source)} knows nothing like it.</small></li>{/each}
        </ul>
        {#if found.source === "discogs"}<Discogs />{/if}
      {/if}
    {/if}
  {/snippet}
</Load>

<style>
  .beside {
    flex: 1;
    min-width: 0;
  }
</style>
