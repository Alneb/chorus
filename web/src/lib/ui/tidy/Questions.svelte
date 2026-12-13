<script lang="ts">
  // Pairs chorus is not sure about: one thing, or two?
  import { api, type Schemas } from "../../api/client";
  import { curation } from "../../curation.svelte";
  import { must } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { event, evidence, KINDS, side, words } from "../../tidy";
  import Load from "../Load.svelte";
  import Named from "./Named.svelte";
  type Review = Schemas["ReviewDto"];
  const SIZE = 50;
  const ASKS: Partial<Record<Schemas["ReviewKind"], [string, string, string]>> = {
    merge_recordings: ["Is this one song?", "One song", "Two songs"], merge_releases: ["Is this one edition?", "One edition", "Two editions"],
    group_editions: ["Are these editions of one album?", "One album", "Two albums"], merge_artists: ["Is this one artist?", "One artist", "Two artists"],
  };

  let items: Review[] = $state.raw([]);
  let total = $state(0);

  async function load(): Promise<void> {
    const page = must(await api.GET("/api/reviews", { params: { query: { state: "open", limit: SIZE } } }));
    items = page.items;
    total = page.total;
    curation.open = page.open;
  }

  async function decide(r: Review, verdict: Schemas["Verdict"]): Promise<void> {
    const { event: done } = must(await api.POST("/api/reviews/{id}", { params: { path: { id: r.id } }, body: { verdict } }));
    items = items.filter((x) => x.id !== r.id);
    total--;
    const undo = done === null || done === undefined ? undefined : { label: "Undo", act: async () => { must(await api.POST("/api/history/{id}/undo", { params: { path: { id: done } } })); await load(); } };
    notices.say(verdict === "accept" ? event("merge") : event("separate"), undo);
    if (items.length === 0 && total > 0) await load();
  }

  /** The surest ones at once: at 95 % or more chorus is nearly always right. */
  const sure = $derived(items.filter((r) => r.decidable && (r.confidence ?? 0) >= 0.95));
  async function acceptSure(): Promise<void> {
    const { decided } = must(await api.POST("/api/reviews/batch", { body: { decisions: sure.map((r) => ({ id: r.id, verdict: "accept" as const })) } }));
    notices.say(`${count(decided.length, "pair")} made one. Each can be taken back under Changes.`);
    await load();
  }
</script>

<Load {load}>
  {#if sure.length > 1}<button type="button" class="quiet" onclick={() => { notices.attempt(acceptSure()); }}>Make the {sure.length.toLocaleString()} surest pairs one</button>{/if}
  <ul>
    {#each items as r (r.id)}
      {@const [ask, yes, no] = ASKS[r.kind] ?? [words(r.kind), "Yes", "No"]}
      <li class="pair">
        <h3>{ask}{#if r.confidence !== null && r.confidence !== undefined}<small>{Math.round(r.confidence * 100)} % sure</small>{/if}</h3>
        {#each r.sides as s, i (i)}
          <div class="side"><Named it={s.subject} /><small>{s.now === null || s.now === undefined ? KINDS[s.subject.kind] : side(s.now)}</small></div>
        {/each}
        <small class="why">{r.evidence.map(evidence).join(" · ")}</small>
        {#if r.decidable}
          <div class="acts">
            <button type="button" class="quiet" onclick={() => { notices.attempt(decide(r, "accept")); }}>{yes}</button>
            <button type="button" class="quiet" onclick={() => { notices.attempt(decide(r, "reject")); }}>{no}</button>
          </div>
        {/if}
      </li>
    {:else}<li><small>Nothing to decide. New questions come up when the library is read.</small></li>{/each}
  </ul>
  {#if total > items.length}<small>{count(total - items.length, "more question")} after these.</small>{/if}
</Load>

<style>
  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px 20px;
    padding: 14px 0;
  }
  h3,
  .why,
  .acts {
    grid-column: 1 / -1;
  }
  h3 {
    font-weight: 600;
  }
  h3 small {
    margin-inline-start: 10px;
  }
  .side {
    display: grid;
    align-content: start;
    padding: 10px 14px;
    border-radius: var(--radius-control);
    background: var(--hover);
  }
  .acts {
    display: flex;
    gap: 10px;
  }
</style>
