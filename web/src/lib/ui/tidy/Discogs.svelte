<script lang="ts">
  // What Discogs says of a record, asked now and not kept, with the words its terms ask for.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { words } from "../../tidy";
  import Load from "../Load.svelte";
  const { record }: { record?: Schemas["RecordRefDto"] } = $props();
  let open = $state(false);
  let it: Schemas["RecordDto"] | undefined = $state.raw();
  const load = async (): Promise<void> => {
    if (record !== undefined) it = must(await api.GET("/api/metadata/records/{source}/{kind}/{external_id}", { params: { path: { source: record.source, kind: record.kind, external_id: record.external_id } } }));
  };
</script>

{#if record !== undefined}
  <button type="button" class="quiet small" aria-expanded={open} onclick={() => { open = !open; }}>What it says</button>
{/if}
{#if open}
  <Load {load}>
    {#if it !== undefined}
      <dl>{#each it.stated as s, i (i)}<dt>{words(s.field)}</dt><dd>{s.value}</dd>{/each}</dl>
    {/if}
  </Load>
{/if}
{#if open || record === undefined}
  <small>Data provided by <a href={it?.url ?? "https://www.discogs.com/"} target="_blank" rel="noreferrer">Discogs</a>. This application uses Discogs’ API but is not affiliated with, sponsored or endorsed by Discogs. “Discogs” is a trademark of Zink Media, LLC.</small>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 2px 12px;
    margin: 6px 0;
  }
  dt {
    color: var(--ink-soft);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
</style>
