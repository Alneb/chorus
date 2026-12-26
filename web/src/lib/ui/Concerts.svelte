<script lang="ts">
  // The whole concerts of an artist on YouTube, to listen to. Shown only when somebody asks for them: every search
  // counts against what YouTube lets the server ask.
  import { concerts } from "../data";
  import ListedSongs from "./ListedSongs.svelte";
  import Load from "./Load.svelte";
  const { name }: { name: string } = $props();
</script>

<Load load={() => concerts(name)}>
  {#snippet meanwhile()}<p role="status">Looking for whole concerts on YouTube…</p>{/snippet}
  {#snippet children(found)}
    {#if found.songs.length > 0}<ListedSongs tracks={found.songs} cover={undefined} loose />
    {:else}<p>YouTube has no whole concert of theirs.</p>{/if}
  {/snippet}
</Load>

<style>
  p {
    padding: 8px var(--side) 14px;
    color: var(--ink-soft);
  }
</style>
