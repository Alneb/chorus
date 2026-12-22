<script lang="ts">
  // Two things side by side in words: what differs first and plain to see, what is equal in one line.
  import { compare, type Known } from "../../questions";
  const { left, right, names }: { left: Known; right: Known; names: [string, string] } = $props();
  const { differ, same } = $derived(compare(left, right));
  const list = new Intl.ListFormat("en");
</script>

{#if differ.length > 0}
  <table>
    <caption class="hidden">What differs</caption>
    <thead class="hidden"><tr><th scope="col">What</th><th scope="col">{names[0]}</th><th scope="col">{names[1]}</th></tr></thead>
    <tbody>
      {#each differ as f (f.name)}
        <tr><th scope="row">{f.name}</th>{#each f.sides as s, i (i)}<td class:none={s === ""}>{s === "" ? "not known" : s}</td>{/each}</tr>
      {/each}
    </tbody>
  </table>
{/if}
{#if same.length > 0}<small class="same">{differ.length === 0 ? "Everything known is equal" : "Equal"}: {list.format(same)}</small>{/if}

<style>
  table {
    width: 100%;
    table-layout: fixed;
    border-collapse: collapse;
  }
  th,
  td {
    padding: 7px 10px 7px 0;
    border-top: 1px solid var(--line);
    text-align: start;
    vertical-align: top;
    overflow-wrap: anywhere;
  }
  th {
    width: 96px;
    color: var(--ink-soft);
    font-weight: 400;
  }
  td {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .none {
    color: var(--ink-soft);
    font-weight: 400;
  }
  .same {
    color: var(--ink-soft);
  }
  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  @media (max-width: 720px) {
    th {
      width: 74px;
    }
  }
</style>
