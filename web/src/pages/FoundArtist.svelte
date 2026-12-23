<script lang="ts">
  // An artist with every album, wherever the albums are.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { artistSongs, foundArtistInfo, fullArtist, type Track } from "../lib/data";
  import { count } from "../lib/format";
  import { others } from "../lib/discography";
  import { artistCard, gathered, playListed, remembered, type Listed } from "../lib/found";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { href, parse, router, type Route } from "../lib/router.svelte";
  import { adding } from "../lib/ui/adding.svelte";
  import About from "../lib/ui/About.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Discography from "../lib/ui/Discography.svelte";
  import FoundCards from "../lib/ui/FoundCards.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { menu } from "../lib/ui/menu.svelte";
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

  /** One who is here has the library’s page. */
  function page({ at: where, name }: Schemas["CreditedArtistDto"]): Route {
    const ours = parse(`/artist/${(where ?? "").replace(/^chorus:/, "")}`);
    return where?.startsWith("chorus:") === true && ours.page === "artist" ? ours : { page: "found", what: "artist", at: where ?? `name:${name}` };
  }

  /** The menu is about the songs they are known for, once those have their places. */
  function more(e: MouseEvent, name: string, songs: readonly Listed[]): void {
    const gather = (then: (tracks: Track[]) => void) => (): void => {
      notices.attempt(gathered(songs).then((tracks) => { if (tracks.length > 0) then(tracks); }));
    };
    menu.open(e, [
      { label: "Play next", icon: "queue", quick: true, act: gather((t) => { player.playNext(t.map((x) => x.id)); }) },
      { label: "Add to queue", icon: "list", quick: true, act: gather((t) => { player.enqueue(t.map((x) => x.id)); }) },
      { label: "Add to a playlist…", icon: "plus", quick: true, act: gather((t) => { adding.tracks = t; }) },
    ], `Popular songs of ${name}`);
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
{#snippet people(what: string, who: readonly Schemas["CreditedArtistDto"][])}
  {#if who.length > 0}<dt>{what}</dt><dd>{#each who as p, i (i)}{i > 0 ? ", " : ""}<a href={href(page(p))}>{p.name}</a>{/each}</dd>{/if}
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
            {#snippet children(known)}{#if known !== undefined && known.songs.length > 0}{@render buttons(known.songs, false)}<button type="button" class="round" aria-haspopup="menu" aria-label="More about {a.name}" onclick={(e) => { more(e, a.name, known.songs); }}><Icon name="more" /></button>{/if}{/snippet}
          </Load>
        {/key}
      {/snippet}
    </PageHead>
    {#key a.at}
      <Popular at={a.at} />
      <Discography name={a.name} albums={[]} elsewhere={others(a.albums)} />
      <FoundCards title="Near artists you have" cards={(a.near ?? []).map((n) => artistCard(n))} row round />
      <!-- Once their page is answered, not remembered: by its albums the server tells them from a namesake. -->
      <Load extra load={() => fullArtist(at).then((w) => foundArtistInfo(w.at)).catch(() => foundArtistInfo.last(a.at))} last={() => foundArtistInfo.last(a.at)}>{#snippet children(info)}{#if info !== undefined}{#if (info.members ?? []).length + (info.member_of ?? []).length > 0}<dl>{@render people("Members", info.members ?? [])}{@render people("Member of", info.member_of ?? [])}</dl>{/if}<About {info} />{/if}{/snippet}</Load>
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
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 9px 22px;
    padding: 14px 28px;
  }
  a:hover {
    text-decoration: underline;
  }
  @media (max-width: 720px) {
    dl {
      padding-inline: 18px;
    }
  }
</style>
