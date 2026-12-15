<script lang="ts">
  // "Download" on a list's page (a playlist; albums have “Download the rest”): every song of it that
  // only streams becomes a file in the library, in the format chosen here (or the server's setting).
  import type { Schemas } from "../api/client";
  import type { Track } from "../data";
  import { download, FORMAT_ORDER, formatOf, ownable } from "../downloads";
  import { count } from "../format";
  import { notices } from "../notices.svelte";
  import Icon from "./Icon.svelte";
  const { tracks }: { tracks: readonly Track[] } = $props();
  const own = $derived(ownable(tracks));
  type Format = Schemas["DownloadFormat"];
  let choice: Format | "default" = $state("default");
  const cost = $derived(choice === "default" ? "Made as the server's download format in Settings says." : formatOf(choice).cost);
</script>

{#if own.length > 0}
  <span class="download-all">
    <label>
      <span>Format</span>
      <select class="field" bind:value={choice} aria-label="Download format">
        <option value="default">Server default</option>
        {#each FORMAT_ORDER as f (f)}<option value={f}>{formatOf(f).name}</option>{/each}
      </select>
    </label>
    <button type="button" class="quiet" title="Download {count(own.length, 'streamed song')} into the library" onclick={() => { notices.attempt(download(own, choice === "default" ? undefined : choice)); }}>
      <Icon name="down" />Download {own.length.toLocaleString()}
    </button>
    <small>{cost}</small>
  </span>
{/if}

<style>
  .download-all {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
    max-width: 520px;
  }
  label {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    color: var(--ink-soft);
  }
  select {
    max-width: 230px;
  }
  small {
    flex-basis: 100%;
    color: var(--ink-soft);
    line-height: 1.35;
  }
</style>
