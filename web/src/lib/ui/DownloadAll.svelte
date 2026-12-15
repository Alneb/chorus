<script lang="ts">
  // "Download" on a list's page (a playlist; albums have “Download the rest”): every song of it that
  // only streams becomes a file in the library.
  import type { Track } from "../data";
  import { download, ownable } from "../downloads";
  import { count } from "../format";
  import { notices } from "../notices.svelte";
  import Icon from "./Icon.svelte";
  const { tracks }: { tracks: readonly Track[] } = $props();
  const own = $derived(ownable(tracks));
</script>

{#if own.length > 0}
  <button type="button" class="quiet" title="Download {count(own.length, 'streamed song')} into the library" onclick={() => { notices.attempt(download(own)); }}>
    <Icon name="down" />Download {own.length.toLocaleString()}
  </button>
{/if}
