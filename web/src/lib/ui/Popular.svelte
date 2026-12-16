<script lang="ts">
  // The songs an artist is known for. A start from any of them plays them all.
  import { artistSongs } from "../data";
  import type { Source } from "../player";
  import ListedSongs from "./ListedSongs.svelte";
  import Load from "./Load.svelte";
  const { at, source }: { at: string; source?: Source } = $props();
  const FIRST = 5;
  let more = $state(false);
</script>

<!-- Nobody can tell, or nobody answers: the page is whole without it. -->
<Load extra load={() => artistSongs(at).catch(() => undefined)} last={() => artistSongs.last(at)}>
  {#snippet children(known)}
    {#if known !== undefined && known.songs.length > 0}
      <section>
        <h2>Popular</h2>
        <ListedSongs tracks={known.songs} cover={undefined} {...source === undefined ? {} : { source }} ranked shown={more ? known.songs.length : FIRST} />
        {#if known.songs.length > FIRST}<button type="button" aria-expanded={more} onclick={() => { more = !more; }}>{more ? "Show less" : "See more"}</button>{/if}
      </section>
    {/if}
  {/snippet}
</Load>

<style>
  section {
    padding: 8px 0 14px;
  }
  h2 {
    padding: 0 28px 8px;
  }
  section :global(ul) {
    padding-bottom: 0;
  }
  button {
    min-height: 44px;
    margin-inline-start: 28px;
    color: var(--ink-soft);
    font-weight: 650;
  }
  button:hover {
    color: var(--ink);
  }
  @media (max-width: 720px) {
    h2 {
      padding-inline: 18px;
    }
    button {
      margin-inline-start: 18px;
    }
  }
</style>
