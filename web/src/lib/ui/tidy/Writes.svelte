<script lang="ts">
  // The song a file without tags seems to be: what a yes writes into it, and who says so.
  import type { Schemas } from "../../api/client";
  import { source, tagName } from "../../tidy";
  const { tags, from }: { tags: readonly Schemas["TagSet"][]; from: readonly Schemas["ProposalDto"][] } = $props();
</script>

<div>
  <table>
    <caption class="hidden">What is written</caption>
    <tbody>
      {#each tags as t (t.field)}<tr><th scope="row">{tagName(t.field)}</th><td>{t.values.join("; ")}</td></tr>{/each}
    </tbody>
  </table>
  <small>
    From
    {#each from as f, i (f.record.source)}{i === 0 ? "" : ", "}{#if typeof f.url === "string"}<a href={f.url} target="_blank" rel="noreferrer">{source(f.record.source)}</a>{:else}{source(f.record.source)}{/if}{/each}
  </small>
</div>

<style>
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th,
  td {
    padding: 3px 10px 3px 0;
    text-align: start;
    vertical-align: top;
    overflow-wrap: anywhere;
  }
  th {
    width: 120px;
    font-weight: 400;
  }
  th,
  small {
    color: var(--ink-soft);
  }
  a {
    text-decoration: underline;
  }
</style>
