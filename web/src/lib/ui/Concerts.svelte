<script lang="ts">
  // The whole concerts of an artist on YouTube, to listen to. Looked for when somebody asks: every search
  // counts against what YouTube lets the server ask.
  import { concerts } from "../data";
  import ListedSongs from "./ListedSongs.svelte";
  import Load from "./Load.svelte";
  const { name }: { name: string } = $props();
  let asked = $state(false);
</script>

<section>
  <h2>Concerts</h2>
  {#if asked}
    <Load load={() => concerts(name)}>
      {#snippet meanwhile()}<p role="status">Looking on YouTube…</p>{/snippet}
      {#snippet children(found)}
        {#if found.songs.length > 0}<ListedSongs tracks={found.songs} cover={undefined} loose />
        {:else}<p>YouTube has no whole concert of theirs.</p>{/if}
      {/snippet}
    </Load>
  {:else}
    <button type="button" class="quiet" onclick={() => { asked = true; }}>Look for whole concerts on YouTube</button>
  {/if}
</section>

<style>
  section {
    padding: 8px 0 14px;
  }
  h2 {
    padding: 0 28px 8px;
  }
  p {
    padding: 0 28px;
    color: var(--ink-soft);
  }
  button {
    margin-inline-start: 28px;
  }
  @media (max-width: 720px) {
    h2,
    p {
      padding-inline: 18px;
    }
    button {
      margin-inline-start: 18px;
    }
  }
</style>
