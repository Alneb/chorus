<script lang="ts" generics="T">
  // A list of which only the first are shown until somebody asks for the rest.
  import type { Snippet } from "svelte";
  // eslint-disable-next-line @typescript-eslint/no-redundant-type-constituents -- `T` is the caller's, not `unknown`
  const { of, few = 10, row }: { of: readonly T[]; few?: number; row: Snippet<[T]> } = $props();
  let all = $state(false);
</script>

<ul>
  {#each all ? of : of.slice(0, few) as one, i (i)}{@render row(one)}{/each}
</ul>
{#if of.length > few}<button type="button" class="quiet small" aria-expanded={all} onclick={() => { all = !all; }}>{all ? "Show less" : "See more"}</button>{/if}
