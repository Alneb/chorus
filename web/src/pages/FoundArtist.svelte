<script lang="ts">
  // An artist with every album, wherever the albums are.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { fullArtist } from "../lib/data";
  import { count } from "../lib/format";
  import { others } from "../lib/discography";
  import { remembered } from "../lib/found";
  import { parse, router } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Discography from "../lib/ui/Discography.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Popular from "../lib/ui/Popular.svelte";
  const { at }: { at: string } = $props();

  /** An artist the library knows has one page: the library's. */
  async function load(): Promise<Schemas["FullArtistDto"]> {
    const a = await fullArtist(at);
    const route = parse(`/artist/${a.at.replace(/^chorus:/, "")}`);
    if (a.at.startsWith("chorus:") && route.page === "artist") router.instead(route);
    return a;
  }
</script>

{#snippet meanwhile()}
  {@const card = remembered(at)}
  {#if card === undefined}<p class="wait" role="status">Asking for their albums…</p>
  {:else}
    {#snippet portrait()}<Cover url={card.cover} name={card.title} size={216} round />{/snippet}
    <PageHead title={card.title} picture={portrait}><p role="status">Asking for their albums…</p></PageHead>
  {/if}
{/snippet}
<Load on={changes.library} {load} last={() => fullArtist.last(at)} {meanwhile}>
  {#snippet children(a)}
    {#snippet portrait()}<Cover url={a.picture_url} name={a.name} size={216} round />{/snippet}
    <PageHead title={a.name} picture={portrait}><p>{count(a.albums.length, "album")}{a.complete ? "" : ", and maybe more"}</p></PageHead>
    {#key a.at}
      <Popular at={a.at} />
      <Discography name={a.name} albums={[]} elsewhere={others(a.albums)} />
    {/key}
  {/snippet}
</Load>

<style>
  .wait {
    padding: 14px 28px;
  }
  p {
    color: var(--ink-soft);
  }
</style>
