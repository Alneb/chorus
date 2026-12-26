<script lang="ts">
  // One question: both sides, what chorus would answer, and the answers; how the two differ is a press away.
  import type { Schemas } from "../../api/client";
  import { advice, asks, does, type Known } from "../../questions";
  import { evidence, knownOf, knownRecord } from "../../tidy";
  import Compared from "./Compared.svelte";
  import Proposal from "./Proposal.svelte";
  import Side from "./Side.svelte";
  import Writes from "./Writes.svelte";
  interface Props {
    it: Schemas["ReviewDto"];
    decide: (verdict: Schemas["Verdict"]) => void;
    /** Another of the proposed records is the right one. */
    take: (record: Schemas["RecordRefDto"]) => void;
    later: () => void;
  }
  const { it, decide, take, later }: Props = $props();
  const words = $derived(asks(it.kind));
  const hint = $derived(it.decidable ? advice(it) : undefined);
  const writes = $derived(it.writes ?? []);
  /** The records it may be: one of them is right. Those behind a file's tags all say the same song. */
  const [first, ...others] = $derived(writes.length > 0 ? [] : (it.candidates ?? []));
  const ours = $derived(it.sides.flatMap((s) => (s.now === null || s.now === undefined ? [] : [s.now])));
  /** Both sides in words; none while one of them is gone. */
  const both = $derived.by((): { left: Known; right: Known; names: [string, string] } | undefined => {
    const [a, b] = ours;
    if (a === undefined) return undefined;
    if (first !== undefined) return { left: { ...knownOf(a), length: "", format: "", from: "", folder: "", code: "", id: "", album: "" }, right: knownRecord(first), names: ["Yours", "The other"] };
    return b === undefined ? undefined : { left: knownOf(a), right: knownOf(b), names: ["The first", "The second"] };
  });
</script>

<article data-question aria-label={words.ask}>
  <div class="sides">
    {#each it.sides as s, i (i)}<Side it={s} />{/each}
    {#if first !== undefined}<Proposal it={first} />{/if}
    {#if writes.length > 0}<Writes tags={writes} from={it.candidates ?? []} />{/if}
  </div>
  {#if hint !== undefined}<p><b>Suggested: {hint.verdict === "accept" ? words.yes : words.no}.</b> {hint.why}</p>{/if}
  <div class="acts">
    {#if it.decidable}
      <button type="button" class={hint?.verdict === "accept" ? "go" : "quiet"} data-yes onclick={() => { decide("accept"); }}>{words.yes}</button>
      <button type="button" class={hint?.verdict === "reject" ? "go" : "quiet"} data-no onclick={() => { decide("reject"); }}>{words.no}</button>
    {/if}
    <button type="button" class="quiet soft" data-later onclick={later}>Not now</button>
  </div>
  <details>
    <summary class="soft">More about it</summary>
    <div class="more">
      {#if both !== undefined}<Compared {...both} />{/if}
      <small class="soft">chorus sees: {it.evidence.map(evidence).join(" · ")}</small>
      {#if it.decidable && does(it.kind) !== ""}<small class="soft">{words.yes}: {does(it.kind)}</small>{/if}
    </div>
  </details>
  {#if others.length > 0}
    <details>
      <summary>{others.length === 1 ? "Or this one" : `Or one of these ${String(others.length)}`}</summary>
      {#each others as o (o.record.external_id)}
        <div class="other"><Proposal it={o} /><button type="button" class="quiet small" onclick={() => { take(o.record); }}>This one</button></div>
      {/each}
    </details>
  {/if}
</article>

<style>
  article {
    display: grid;
    gap: 12px;
    padding: 18px 20px;
    border: 1px solid transparent;
    border-radius: var(--radius-panel);
    background: var(--card);
  }
  article:focus-within {
    border-color: var(--accent);
  }
  .sides {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 230px), 1fr));
    gap: 16px 24px;
  }
  .more {
    display: grid;
    gap: 12px;
    padding-top: 12px;
  }
  .soft {
    color: var(--ink-soft);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }
  .other {
    display: flex;
    flex-wrap: wrap;
    gap: 14px;
    align-items: center;
    justify-content: space-between;
    padding-top: 12px;
  }
  summary {
    cursor: pointer;
  }
  @media (max-width: 720px) {
    .acts .go {
      flex: 1 0 100%;
      justify-content: center;
    }
    .acts .quiet {
      flex: 1 1 auto;
      justify-content: center;
      min-height: 44px;
    }
  }
</style>
