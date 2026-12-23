<script lang="ts">
  // Decades, then the years of the one chosen. `null`: every year.
  import { api, type Schemas } from "../api/client";
  import { must } from "../data";
  import { changes } from "../changes.svelte";
  import Load from "./Load.svelte";

  /** Both included, latest first. */
  export interface Span { from: number; to: number }
  const { span, choose }: { span: Span | null; choose: (s: Span | null) => void } = $props();

  const years = async (): Promise<Schemas["YearDto"][]> => must(await api.GET("/api/library/years"));
  const start = (year: number): number => Math.floor(year / 10) * 10;
  const decades = (all: Schemas["YearDto"][]): number[] => [...new Set(all.map((y) => start(y.year)))];
  const decade = $derived(span === null ? null : start(span.to));
  const whole = (d: number): Span => ({ from: d + 9, to: d });
</script>

{#snippet chip(label: string, on: boolean, to: Span | null, title?: string)}
  <button type="button" class="quiet small" aria-pressed={on} {title} onclick={() => { choose(to); }}>{label}</button>
{/snippet}

<Load extra on={changes.library} load={years}>
  {#snippet children(all)}
    {#if all.length > 1}
      <div role="group" aria-label="Years">
        {@render chip("All years", span === null, null)}
        {#each decades(all) as d (d)}{@render chip(`${String(d)}s`, d === decade, whole(d))}{/each}
      </div>
      {#if decade !== null}
        <div role="group" aria-label="Years of the {decade}s">
          {#each all.filter((y) => start(y.year) === decade) as y (y.year)}
            {@const on = span?.from === y.year && span.to === y.year}
            {@render chip(String(y.year), on, on ? whole(decade) : { from: y.year, to: y.year }, `${String(y.albums)} albums`)}
          {/each}
        </div>
      {/if}
    {/if}
  {/snippet}
</Load>

<style>
  div {
    display: flex;
    gap: 8px;
    padding: 0 28px 12px;
    overflow-x: auto;
    scrollbar-width: none;
  }
  button {
    flex: none;
  }
  @media (max-width: 720px) {
    div {
      padding-inline: 18px;
    }
  }
</style>
