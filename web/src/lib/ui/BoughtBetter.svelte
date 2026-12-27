<script lang="ts">
  // An album bought at Bandcamp whose files here lose sound: it can come without a loss. The files here stay beside it.
  import { api } from "../api/client";
  import { bandcamp } from "../bandcamp.svelte";
  import { curation } from "../curation.svelte";
  import { must, type Track } from "../data";
  import { lossy } from "../format";
  import { notices } from "../notices.svelte";
  const { id, tracks }: { id: string; tracks: readonly Track[] } = $props();
  const bought = $derived(bandcamp.albums.get(id));
  const worse = $derived(tracks.some(lossy));

  async function fetchIt(purchase: string): Promise<void> {
    must(await api.POST("/api/bandcamp/fetch", { body: { purchases: [purchase] } }));
    await bandcamp.load();
  }
</script>

{#if curation.adds && worse && bought !== undefined}
  {#if bought.state === "waiting"}<p role="status">Its full quality is on the way from Bandcamp.</p>
  {:else if bought.state === "there" || bought.state === "failed"}
    <p>You bought this at Bandcamp, and the files here are compressed.
      <button type="button" class="quiet small" onclick={() => { notices.attempt(fetchIt(bought.id)); }}>Get it in full quality</button></p>
    {#if bought.state === "failed"}<p role="status">It couldn’t be downloaded: {bought.reason}</p>{/if}
  {/if}
{/if}

<style>
  p {
    padding: 8px var(--side) 4px;
    color: var(--ink-soft);
  }
</style>
