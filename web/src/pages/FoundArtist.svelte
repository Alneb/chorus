<script lang="ts">
  // An artist with every album, wherever the albums are.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { fullArtist } from "../lib/data";
  import { count } from "../lib/format";
  import { parse, router } from "../lib/router.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import WholeArtist from "../lib/ui/WholeArtist.svelte";
  const { at }: { at: string } = $props();

  /** An artist the library knows has one page: the library's. */
  async function load(): Promise<Schemas["FullArtistDto"]> {
    const a = await fullArtist(at);
    const route = parse(`/artist/${a.at.replace(/^chorus:/, "")}`);
    if (a.at.startsWith("chorus:") && route.page === "artist") router.instead(route);
    return a;
  }
</script>

<Load on={changes.library} {load} waiting="Opening the artist…">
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
