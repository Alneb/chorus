<script lang="ts">
  // The names of a song list's columns.
  import type { Column } from "./columns";
  /** `same`: the format all its songs have. */
  const { template, has, same, grips }: { template: string; has: (c: Column) => boolean; same: string | undefined; grips: boolean } = $props();
</script>

<div class="head" aria-hidden="true" style:grid-template-columns={template}>
  <span class="no">#</span>
  {#if has("cover")}<span></span>{/if}
  <span class="cut">Song{#if same !== undefined}<span class="same">all {same}</span>{/if}</span>
  {#if has("album")}<span>Album</span>{/if}
  {#if has("year")}<span class="end">Year</span>{/if}
  {#if has("format")}<span>Format</span>{/if}
  <span></span>
  <span class="end">Length</span>
  <span></span>
  {#if grips}<span></span>{/if}
</div>

<style>
  .head {
    display: grid;
    gap: 14px;
    align-items: center;
    padding: 0 10px;
    position: sticky;
    top: 0;
    z-index: 2;
    height: 38px;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  .no {
    text-align: center;
  }
  .end {
    text-align: end;
  }
  .same::before {
    content: "· ";
    margin-inline-start: 0.35em;
  }
</style>
