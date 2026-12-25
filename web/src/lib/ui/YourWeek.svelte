<script lang="ts">
  // The songs of the last seven days, on Home.
  import { changes } from "../changes.svelte";
  import { count } from "../format";
  import { week } from "../listening";
  import Load from "./Load.svelte";

  /** `statistics`: leads to their page, which a guest doesn't have. */
  const { statistics = true }: { statistics?: boolean } = $props();
</script>

<Load extra on={changes.history} load={week}>
  {#snippet children(w)}
    {#if w.total > 0}
      {@const top = Math.max(...w.days.map((d) => d.songs), 1)}
      <section class="week">
        <h2>Your week {#if statistics}<a class="these" href="/stats">Statistics</a>{/if}</h2>
        <p>{w.whole ? "" : "More than "}{count(w.total, "song")}{#if w.most !== undefined}, mostly {w.most}{/if}</p>
        <ol class="days">
          {#each w.days as d, i (i)}
            <li aria-label="{d.name}: {count(d.songs, "song")}" title={count(d.songs, "song")}>
              <i class:today={i === 6} style:height="{(d.songs / top) * 100}%"></i><small>{i === 6 ? "Today" : d.name}</small>
            </li>
          {/each}
        </ol>
      </section>
    {/if}
  {/snippet}
</Load>

<style>
  h2 {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  .week p {
    margin-bottom: 16px;
    color: var(--ink-soft);
  }
  .days {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 8px;
    height: 140px;
  }
  .days li {
    display: grid;
    grid-template-rows: 1fr auto;
    align-items: end;
    text-align: center;
  }
  .days i {
    display: block;
    min-height: 3px;
    border-radius: 5px;
    background: color-mix(in oklab, var(--ink) 20%, var(--panel));
  }
  .days .today {
    background: var(--fill);
  }
  .days small {
    margin-top: 5px;
  }
  @media (max-width: 720px) {
    .days {
      height: 96px;
    }
  }
</style>
