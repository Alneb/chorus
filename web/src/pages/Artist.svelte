<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { album, appearsOn, artistInfo, artistSongs, fullArtist, learn, messageOf, profile, relatedArtists } from "../lib/data";
  import { artistCard, bandOf, nearness, playListed } from "../lib/found";
  import { prefs } from "../lib/prefs.svelte";
  import { mine, others, type Elsewhere, type Mine } from "../lib/discography";
  import { count } from "../lib/format";
  import { player } from "../lib/player";
  import { begun } from "../lib/player/latest";
  import { href, type Route } from "../lib/router.svelte";
  import { tieName } from "../lib/ties";
  import { unanswered } from "../lib/trouble";
  import { openMenu } from "../lib/ui/actions";
  import KeepHere from "../lib/ui/KeepHere.svelte";
  import About from "../lib/ui/About.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import FoundCards from "../lib/ui/FoundCards.svelte";
  import Load from "../lib/ui/Load.svelte";
  import Discography from "../lib/ui/Discography.svelte";
  import MostPlayed from "../lib/ui/MostPlayed.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import PlayButtons from "../lib/ui/PlayButtons.svelte";
  import PlayedOften from "../lib/ui/PlayedOften.svelte";
  import Popular from "../lib/ui/Popular.svelte";
  import Relations from "../lib/ui/Relations.svelte";
  import Stars from "../lib/ui/Stars.svelte";
  import { sorts } from "../lib/ui/sorting.svelte";
  const { id }: { id: Schemas["ArtistUid"] } = $props();

  const of = $derived({ kind: "artist", id } as const);

  /** Their albums that aren't here, in one list with the library's (owner, 2026-12-26): as they were known at the last
   *  visit, then as they are told now. */
  let elsewhere: readonly Elsewhere[] = $state.raw([]);
  let told: "asking" | "partly" | "whole" | { silent: string } = $state.raw("asking");
  /** A slow source goes on looking after the page was answered. */
  const AGAIN_MS = 5000;
  $effect(() => {
    const of = id;
    elsewhere = [];
    told = "asking";
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ask = (again: boolean): void => {
      fullArtist(`chorus:${of}`).then(
        (w) => {
          if (of !== id) return;
          const albums = others(w.albums);
          told = albums.length === 0 && w.why !== null && w.why !== undefined ? { silent: unanswered(w.why) } : w.complete ? "whole" : "partly";
          if (albums.length > 0 || w.complete) elsewhere = albums;
          if (!w.complete && again) timer = setTimeout(() => { ask(false); }, AGAIN_MS);
        },
        (e: unknown) => { if (of === id) told = { silent: messageOf(e) }; },
      );
    };
    void fullArtist.last(`chorus:${of}`).then((w) => { if (w !== undefined && of === id && told === "asking") elsewhere = others(w.albums); });
    ask(true);
    return () => { clearTimeout(timer); };
  });

  async function play(albums: readonly Mine[], shuffled: boolean): Promise<void> {
    const still = begun();
    const pages = await Promise.all(albums.map((a) => album(a.id)));
    if (!still()) return;
    const tracks = pages.flatMap((p) => p.tracks);
    learn(tracks);
    const ids = tracks.map((t) => t.id);
    if (shuffled) player.shuffle({ kind: "artist", id }, ids);
    else player.play({ kind: "artist", id }, ids);
  }

  function related(p: Schemas["ArtistProfile"]): [string, { name: string; to: Route }[]][] {
    const named = p.relations.map((r) => [tieName(r), r] as const);
    return [...new Set(named.map(([name]) => name))].map((name) => [name, named.filter(([n]) => n === name).map(([, r]) => ({ name: r.name, to: { page: "artist", id: r.artist } }))]);
  }
</script>

<Load on={changes.library} load={() => profile(id)} last={() => profile.last(id)}>
  {#snippet children(a)}
    {@const owned = mine(a.groups)}
    {@const playing = sorts.arrange("artist", owned, (x) => ({ title: x.title, year: x.year, added: x.added }))}
    <!-- An artist nobody pictured is shown by an album (COVER-ART.md). -->
    {@const album = owned.find((g) => g.cover_url)?.cover_url}
    {#snippet head(url: string | null | undefined)}
        {#snippet portrait()}<Cover {url} name={a.name} size={216} round />{/snippet}
        <PageHead title={a.name} picture={portrait}>
          <p class="soft">{#if (a.disambiguation ?? "") !== ""}{a.disambiguation} · {/if}<a href={href({ page: "edit", of: { kind: "artist", id: a.id } })} title="Change genres">{(a.genres ?? []).length === 0 ? "Add genres" : (a.genres ?? []).slice(0, 3).join(", ")}</a> · {count(owned.length, "album")}</p>
          <PlayedOften of={{ kind: "artist", id }} />
          <Stars {of} title={a.name} />
          {#snippet acts()}
            {#if playing.length > 0}<PlayButtons play={(shuffled) => play(playing, shuffled)} />
            {:else}
              <!-- With no file of theirs here, what they are best known for plays. -->
              <Load extra load={() => artistSongs(`chorus:${id}`).catch(() => undefined)} last={() => artistSongs.last(`chorus:${id}`)}>
                {#snippet meanwhile()}<PlayButtons disabled play={() => Promise.resolve()} />{/snippet}
                {#snippet children(known)}<PlayButtons disabled={known === undefined || known.songs.length === 0} play={(shuffled: boolean) => playListed(known?.songs ?? [], { source: of, shuffled: shuffled || player.shuffled })} />{/snippet}
              </Load>
            {/if}
            <Heart {of} title={a.name} />
            <KeepHere kind="artist" {id} title={a.name} />
            <button type="button" class="round" aria-haspopup="menu" aria-label="More about {a.name}" onclick={(e) => { openMenu(e, { kind: "artist", artist: { id, name: a.name } }); }}><Icon name="more" /></button>
          {/snippet}
        </PageHead>
    {/snippet}
    <!-- The name and the buttons don't wait for the picture's address. -->
    <Load load={() => artistInfo(id).catch(() => undefined)} last={() => artistInfo.last(id)}>
      {#snippet meanwhile()}{@render head(undefined)}{/snippet}
      {#snippet children(info)}{@render head(info?.picture?.url ?? album)}{/snippet}
    </Load>
    {#key id}
      <Popular at={`chorus:${id}`} name={a.name} {id} source={of} />
      <Discography name={a.name} albums={owned} {elsewhere} />
      {#if !(prefs.ownedOnly && owned.length > 0)}
        {#if told === "asking" && elsewhere.length === 0}<p class="asking soft" role="status">Looking for their other albums…</p>
        {:else if told === "partly"}<p class="asking soft">There may be more albums than these.</p>
        {:else if typeof told === "object"}<p class="asking soft">Their other albums can’t be looked up now. {told.silent}</p>{/if}
      {/if}
      <Load extra on={changes.library} load={() => appearsOn(id)} last={() => appearsOn.last(id)}>
        {#snippet children(songs)}{#if songs.length > 0}<div class="most"><MostPlayed title="Also on" songs={songs.map((track) => ({ track }))} under="album" source={of} all /></div>{/if}{/snippet}
      </Load>
    {/key}
    <Load extra still load={() => relatedArtists(id).catch(() => [])} last={() => relatedArtists.last(id)}>
      {#snippet children(near)}<FoundCards title="Related artists" cards={near.map((r) => artistCard(r.artist, nearness(r)))} row round />{/snippet}
    </Load>
    <Load extra load={() => artistInfo(id)} last={() => artistInfo.last(id)}>{#snippet children(info)}
      <!-- What the library was told of them comes before MusicBrainz's word. -->
      {@const ours = related(a)}
      <Relations groups={[...ours, ...bandOf(info).filter(([what]) => !ours.some(([known]) => known === what))]} />
      <About {info} name={a.name} />
    {/snippet}</Load>
  {/snippet}
</Load>

<style>
  .soft {
    color: var(--ink-soft);
  }
  .most {
    padding: 8px var(--side) 14px;
  }
  .asking {
    min-height: 44px;
    padding: 14px var(--side);
  }
</style>
