<script lang="ts">
  // An artist with every album, wherever the albums are.
  import { changes } from "../lib/changes.svelte";
  import { fullArtist } from "../lib/data";
  import { count } from "../lib/format";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import WholeArtist from "../lib/ui/WholeArtist.svelte";
  const { at }: { at: string } = $props();
</script>

<Load on={changes.library} load={() => fullArtist(at)} waiting="Opening the artist…">
  {#snippet children(a)}
    <PageHead title={a.name}><p>{count(a.albums.length, "album")}{a.complete ? "" : ", and maybe more"}</p></PageHead>
    <WholeArtist albums={a.albums} />
  {/snippet}
</Load>

<style>
  p {
    color: var(--ink-soft);
  }
</style>
