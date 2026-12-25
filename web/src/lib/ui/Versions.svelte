<script lang="ts">
  // The song on the streaming services: this recording, the others of it, and what other people made of it.
  import type { Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { versions } from "../data";
  import { provider } from "../format";
  import { placed } from "../found";
  import { unanswered } from "../trouble";
  import Load from "./Load.svelte";
  import StreamRow from "./StreamRow.svelte";
  const { recording }: { recording: Schemas["RecordingUid"] } = $props();
  type Hit = Schemas["VersionDto"];

  const load = (): Promise<Schemas["VersionList"]> => versions(recording);
</script>

{#snippet rows(some: readonly Hit[])}
  <div class="song-box"><ul>
    {#each some as h (`${h.provider} ${h.provider_ref}`)}
      <StreamRow title={h.title} artists={h.artists} explicit={h.explicit} album={h.album} mark={h.provider} note={provider(h.provider)} cover={h.cover_url} length={h.duration_ms} fetch={() => placed(h.hit ?? "")} />
    {/each}
  </ul></div>
{/snippet}

<section>
  <Load on={changes.library} {load} waiting="Looking on the streaming services…">
    {#snippet children(all)}
      {@const same = all.versions.filter((h) => h.kin === "same")}
      {@const others = all.versions.filter((h) => h.kin === "version")}
      {@const covers = all.versions.filter((h) => h.kin === "cover")}
      <h2>Also on the streaming services</h2>
      {#if same.length > 0}{@render rows(same)}{:else}<p class="soft">This recording wasn’t found there.</p>{/if}
      {#if others.length > 0}<h2>Other versions to stream</h2>{@render rows(others)}{/if}
      {#if covers.length > 0}<details><summary>Covers <span class="soft figures">{covers.length}</span></summary>{@render rows(covers)}</details>{/if}
      {#if all.silent.length > 0}<p class="soft">There may be more: {all.why === null || all.why === undefined ? `${all.silent.map(provider).join(", ")} didn’t answer in time.` : unanswered(all.why)}</p>{/if}
    {/snippet}
  </Load>
</section>

<style>
  section {
    padding: 0 18px 30px;
  }
  h2,
  summary,
  p {
    padding-inline: 10px;
  }
  .soft {
    color: var(--ink-soft);
  }
  summary {
    padding-block: 12px;
    font-weight: 700;
    cursor: pointer;
  }
</style>
