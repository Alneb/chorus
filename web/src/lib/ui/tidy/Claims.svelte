<script lang="ts">
  // What each source says about one thing, which value is shown, and the source records it is linked to.
  import { untrack } from "svelte";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { clock } from "../../format";
  import { notices } from "../../notices.svelte";
  import { source, words, type Ref } from "../../tidy";
  import Load from "../Load.svelte";
  import Discogs from "./Discogs.svelte";
  import Lookup from "./Lookup.svelte";
  import SideBySide from "./SideBySide.svelte";
  const { of, start }: { of: Exclude<Ref, { kind: "genre" }>; start: { title: string; artist: string } } = $props();
  const path = $derived({ kind: of.kind, id: of.id });
  let it: Schemas["EntitySources"] | undefined = $state.raw();
  let looking = $state(false);
  let beside = $state(false);
  /** The records of this edition that name its songs. */
  const records = $derived(of.kind === "release" ? (it?.links ?? []).filter((l) => !l.blocked && l.record.kind === "release" && l.record.source !== "discogs").map((l) => l.record) : []);

  const load = async (): Promise<void> => { it = must(await api.GET("/api/metadata/{kind}/{id}/sources", { params: { path: untrack(() => path) } })); };

  async function use(field: string, c: Schemas["ClaimDto"]): Promise<void> {
    it = must(await api.POST("/api/metadata/{kind}/{id}/fields/{field}/use", { params: { path: { ...path, field } }, body: { source: c.source, value: c.value } }));
  }

  async function unlink(s: Schemas["Source"]): Promise<void> {
    must(await api.DELETE("/api/metadata/{kind}/{id}/links/{source}", { params: { path: { ...path, source: s } } }));
    await load();
  }

  async function link(record: Schemas["RecordRefDto"]): Promise<void> {
    const { taken } = must(await api.POST("/api/metadata/{kind}/{id}/links", { params: { path }, body: { record } }));
    looking = false;
    notices.say(taken > 0 ? "Another one in your library is linked to it already: make them one." : "Linked");
    await load();
  }
</script>

<Load {load}>
  {#if it !== undefined}
    <ul>
      {#each it.fields as f (f.field)}
        {@const now = f.claims.filter((c) => c.superseded_at === null || c.superseded_at === undefined)}
        <li class="field-row">
          <span class="name">{words(f.field)}{#if f.disagreement}<small>they disagree</small>{/if}</span>
          <div class="claims">
            {#each now as c, i (i)}
              <div><span class="what"><span>{f.field === "duration" ? clock(Number(c.value)) : c.value}</span><small>{source(c.source)}</small></span>
                {#if f.shown_from === c.source}<small>shown</small>{:else if f.disagreement}<button type="button" class="quiet small" onclick={() => { notices.attempt(use(f.field, c)); }}>Use this</button>{/if}</div>
            {/each}
          </div>
        </li>
      {:else}<li><small>No source said anything yet.</small></li>{/each}
      {#each it.links as l (l.record.source + l.record.external_id)}
        <li><span class="what"><span>Linked to {source(l.record.source)}</span><small class="cut">{l.record.external_id}{l.blocked ? " · refused" : ""}</small>{#if l.record.source === "discogs" && !l.blocked}<Discogs record={l.record} />{/if}</span>
          <button type="button" class="quiet small" onclick={() => { notices.attempt(unlink(l.record.source)); }}>Not this one</button></li>
      {/each}
    </ul>
    {#if of.kind === "release" && records.length > 0}
      <button type="button" class="quiet" aria-expanded={beside} onclick={() => { beside = !beside; }}>Compare the songs</button>
      {#if beside}{#key it}<SideBySide release={of.id} {records} />{/key}{/if}
    {/if}
    {#if of.kind !== "release_group"}
      <button type="button" class="quiet" aria-expanded={looking} onclick={() => { looking = !looking; }}>Look it up…</button>
      {#if looking}<Lookup {of} {start} take={(r) => { notices.attempt(link(r)); }} />{/if}
    {/if}
  {/if}
</Load>

<style>
  .field-row {
    align-items: start;
  }
  .name {
    display: grid;
    flex: 0 0 150px;
    color: var(--ink-soft);
  }
  .claims {
    display: grid;
    flex: 1 1 240px;
    gap: 6px;
    min-width: 0;
  }
  .claims div {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .what {
    overflow-wrap: anywhere;
  }
</style>
