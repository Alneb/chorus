<script lang="ts" generics="F">
  // The buttons under a plan: more of its files, doing it, taking it back, closing it.
  import { notices } from "../../notices.svelte";
  import { canUndo, type Plan } from "./plan.svelte";
  const { plan, go, back }: { plan: Plan<F>; /** What does it: "Move 12 files". */ go: string; back: string } = $props();
</script>

{#if plan.work !== undefined}
  {@const w = plan.work}
  <div class="plan-acts">
    {#if plan.more}<button type="button" class="quiet" onclick={() => { notices.attempt(plan.showMore()); }}>Show more</button>{/if}
    {#if w.state === "planned" && w.planned > 0}<button type="button" class="go" onclick={() => { notices.attempt(plan.apply(w)); }}>{go}</button>{/if}
    {#if canUndo(w)}<button type="button" class="quiet" onclick={() => { notices.attempt(plan.undo(w)); }}>{back}</button>{/if}
    {#if w.state !== "running"}<button type="button" class="quiet" onclick={() => { plan.close(); }}>Close</button>{/if}
  </div>
{/if}
