<script lang="ts">
  // The other versions of a song on the streaming services, uploads and concerts included.
  import type { Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { versions } from "../data";
  import { provider, spelt } from "../format";
  import { placed } from "../found";
  import Load from "./Load.svelte";
  import StreamRow from "./StreamRow.svelte";
  const { recording }: { recording: Schemas["RecordingUid"] } = $props();
  type Hit = Schemas["RemoteHitDto"];

  const load = (): Promise<Schemas["VersionList"]> => versions(recording);
  const from = (h: Hit): string => (h.version === "original" || h.version === "unknown" ? provider(h.provider) : `${provider(h.provider)}, ${spelt(h.version)}`);
</script>

<section>
  <h2>Also on the streaming services</h2>
  <Load on={changes.library} {load} waiting="Looking on the streaming services…">
    {#snippet children(all)}
      <div class="song-box"><ul>
        {#each all.versions as h (`${h.provider} ${h.provider_ref}`)}
          <StreamRow title={h.title} artists={h.artists} album={h.album} mark={h.provider} note={from(h)} cover={h.cover_url} length={h.duration_ms} fetch={() => placed(h.hit ?? "")} />
        {:else}<li class="soft">No other version found.</li>{/each}
      </ul></div>
      {#if all.silent.length > 0}<p class="soft">{all.silent.map(provider).join(", ")} didn’t answer, so there may be more.</p>{/if}
    {/snippet}
  </Load>
</section>

<style>
  section {
    padding: 0 18px 30px;
  }
  h2,
  .soft {
    padding-inline: 10px;
  }
  .soft {
    color: var(--ink-soft);
  }
</style>
