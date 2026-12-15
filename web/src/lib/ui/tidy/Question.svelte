<script lang="ts">
  // One question: both sides, why chorus isn't sure, and the answers.
  import type { Schemas } from "../../api/client";
  import { asks } from "../../questions";
  import { evidence } from "../../tidy";
  import Proposal from "./Proposal.svelte";
  import Side from "./Side.svelte";
  interface Props {
    it: Schemas["ReviewDto"];
    decide: (verdict: Schemas["Verdict"]) => void;
    /** Another of the proposed records is the right one. */
    take: (record: Schemas["RecordRefDto"]) => void;
    later: () => void;
  }
  const { it, decide, take, later }: Props = $props();
  const words = $derived(asks(it.kind));
  const [first, ...others] = $derived(it.candidates ?? []);
</script>

<article data-question aria-label={words.ask}>
  <div class="sides">
    {#each it.sides as s, i (i)}<Side it={s} />{/each}
    {#if first !== undefined}<Proposal it={first} />{/if}
  </div>
  <small class="why">{it.evidence.map(evidence).join(" · ")}</small>
  <div class="acts">
    {#if it.decidable}
      <button type="button" class="quiet" data-yes onclick={() => { decide("accept"); }}>{words.yes}</button>
      <button type="button" class="quiet" data-no onclick={() => { decide("reject"); }}>{words.no}</button>
    {/if}
    <button type="button" class="quiet soft" data-later onclick={later}>Not now</button>
  </div>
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
    padding: 16px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  article:focus-within {
    border-color: var(--accent);
  }
  .sides {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 280px), 1fr));
    gap: 16px 24px;
  }
  .why,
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
    .acts .quiet {
      flex: 1 1 auto;
      justify-content: center;
      min-height: 44px;
    }
  }
</style>
