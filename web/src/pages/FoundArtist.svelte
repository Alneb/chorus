<script lang="ts">
  // An artist with every album, wherever the albums are.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { artistSongs, foundArtistInfo, fullArtist } from "../lib/data";
  import { count } from "../lib/format";
  import { others } from "../lib/discography";
  import { artistCard, playListed, remembered, type Listed } from "../lib/found";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { parse, router } from "../lib/router.svelte";
  import About from "../lib/ui/About.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Discography from "../lib/ui/Discography.svelte";
  import FoundCards from "../lib/ui/FoundCards.svelte";
  import Icon from "../lib/ui/Icon.svelte";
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

<!-- What they are best known for plays: of the rest nobody knows what it is until its album is opened. -->
{#snippet buttons(songs: readonly Listed[], asking: boolean)}
  <button type="button" class="go" disabled={asking} onclick={() => { notices.attempt(playListed(songs, { shuffled: player.shuffled })); }}><Icon name="play" fill />Play</button>
  <button type="button" class="quiet" disabled={asking} onclick={() => { notices.attempt(playListed(songs, { shuffled: true })); }}><Icon name="shuffle" />Shuffle</button>
{/snippet}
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
    <PageHead title={a.name} picture={portrait}>
      <p>{count(a.albums.length, "album")}{a.complete ? "" : ", and maybe more"}</p>
      {#snippet acts()}
        {#key a.at}
          <Load extra load={() => artistSongs(a.at).catch(() => undefined)} last={() => artistSongs.last(a.at)}>
            {#snippet meanwhile()}{@render buttons([], true)}{/snippet}
            {#snippet children(known)}{#if known !== undefined && known.songs.length > 0}{@render buttons(known.songs, false)}{/if}{/snippet}
          </Load>
        {/key}
      {/snippet}
    </PageHead>
    {#key a.at}
      <Popular at={a.at} />
      <Discography name={a.name} albums={[]} elsewhere={others(a.albums)} />
      <FoundCards title="Near artists you have" cards={(a.near ?? []).map((n) => artistCard(n))} row round />
      <!-- Once their page is answered, not remembered: by its albums the server tells them from a namesake. -->
      <Load extra load={() => fullArtist(at).then((w) => foundArtistInfo(w.at)).catch(() => foundArtistInfo.last(a.at))} last={() => foundArtistInfo.last(a.at)}>{#snippet children(info)}{#if info !== undefined}<About {info} />{/if}{/snippet}</Load>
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
