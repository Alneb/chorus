<script lang="ts">
  // "Download to the server" for the song that plays: one press, then waiting, how far it is, and a still
  // mark once the file is there. Its place is kept whatever plays, so what stands beside it never moves.
  // Being on this device is something else, and says so elsewhere.
  import type { Track } from "../data";
  import { curation } from "../curation.svelte";
  import { downloading } from "../downloading.svelte";
  import { download, ownable } from "../downloads";
  import { notices } from "../notices.svelte";
  import { router } from "../router.svelte";
  import Icon from "./Icon.svelte";
  import Ring from "./Ring.svelte";
  const { t }: { t: Track } = $props();
  const mark = $derived(downloading.mark(t.recording));
  const file = $derived(t.streamed === null || t.streamed === undefined || downloading.came.has(t.recording));
</script>

{#if curation.adds}
  <span class="place">
    {#if mark?.kind === "going"}
      <button type="button" class="round" aria-label="Downloading {t.title} to the server. {mark.says} See the downloads" title={mark.says} onclick={() => { router.go({ page: "downloads" }); }}>
        <Ring size={24} share={mark.share} />
      </button>
    {:else if file}
      <span class="in" role="img" aria-label="On the server" title="On the server"><Icon name="got" size={20} /></span>
    {:else if mark !== undefined}
      <button type="button" class="round bad" aria-label="{t.title}: {mark.says} See the downloads" title={mark.says} onclick={() => { router.go({ page: "downloads" }); }}><Icon name="info" size={20} /></button>
    {:else if ownable([t]).length > 0}
      <button type="button" class="round" aria-label="Download {t.title} to the server" title="Download to the server" onclick={(e) => { e.stopPropagation(); notices.attempt(download([t])); }}><Icon name="get" size={20} /></button>
    {/if}
  </span>
{/if}

<style>
  .place {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
  }
  .bad {
    color: var(--accent);
  }
  .in {
    display: grid;
    color: var(--ink-soft);
  }
</style>
