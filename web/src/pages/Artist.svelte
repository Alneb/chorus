<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { album, artistInfo, fullArtist, learn, profile, type Album, type Group } from "../lib/data";
  import type { FoundCard } from "../lib/found";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { prefs } from "../lib/prefs.svelte";
  import { href } from "../lib/router.svelte";
  import { openMenu } from "../lib/ui/actions";
  import KeepHere from "../lib/ui/KeepHere.svelte";
  import About from "../lib/ui/About.svelte";
  import AlbumCard from "../lib/ui/AlbumCard.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import Stars from "../lib/ui/Stars.svelte";
  import OwnedOnly from "../lib/ui/OwnedOnly.svelte";
  import FoundOne from "../lib/ui/FoundOne.svelte";
  import { sorts } from "../lib/ui/sorting.svelte";
  const { id }: { id: Schemas["ArtistUid"] } = $props();

  const of = $derived({ kind: "artist", id } as const);

  interface Row { title: string; note: string; year: number | null; added: number | null; shelf: number }
  type Card = Pick<Album, "id" | "name" | "artist" | "cover_url"> & Row;
  type Elsewhere = FoundCard & Row;
  const SHELVES = ["Albums", "Singles and EPs", "Live, compilations and more"];

  /** Albums first; a live album or a compilation is not one of the artist's studio albums. */
  function shelf(g: Group): number {
    if (g.secondary_types.length > 0 || g.primary_type === "broadcast" || g.primary_type === "other") return 2;
    return g.primary_type === "single" || g.primary_type === "ep" ? 1 : 0;
  }

  function cards(groups: readonly Group[]): Card[] {
    return groups.filter((g) => g.owned).flatMap((g) => {
      const edition = g.default_edition;
      if (edition === null || edition === undefined) return [];
      return [{
        id: edition, name: g.title, title: g.title, note: "", artist: g.credit.map((c) => c.credited_as + c.join).join(""),
        cover_url: g.cover_url ?? null, year: g.first_year ?? null, added: g.added_at ?? null, shelf: shelf(g),
      }];
    });
  }

  /** The artist's albums with no file here, from everywhere chorus knows them. */
  const others = (albums: readonly Schemas["AlbumCardDto"][]): Elsewhere[] =>
    albums.filter((a) => a.held === 0).map((a) => {
      const year = Number(a.date?.slice(0, 4) ?? "");
      return {
        to: a.ours === null || a.ours === undefined ? ({ page: "found", what: "album", at: a.at } as const) : ({ page: "album", id: a.ours } as const),
        title: a.title, note: a.date?.slice(0, 4) ?? "", cover: a.cover_url, year: year > 0 ? year : null, added: null,
        shelf: a.album_type === "single" || a.album_type === "ep" ? 1 : a.album_type === "album" || a.album_type === null || a.album_type === undefined ? 0 : 2,
      };
    });

  let elsewhere: Elsewhere[] = $state.raw([]);
  $effect(() => {
    const mine = id;
    elsewhere = [];
    // Without the services the library's own albums still make the page.
    fullArtist(`chorus:${mine}`).then((w) => { if (mine === id) elsewhere = others(w.albums); }, () => undefined);
  });

  async function play(albums: readonly Card[], shuffled: boolean): Promise<void> {
    const pages = await Promise.all(albums.map((a) => album(a.id)));
    const tracks = pages.flatMap((p) => p.tracks);
    learn(tracks);
    const ids = tracks.map((t) => t.id);
    if (shuffled) player.shuffle({ kind: "artist", id }, ids);
    else player.play({ kind: "artist", id }, ids);
  }

  const RELATIONS: Record<Schemas["ArtistRelationKind"], [string, string]> = {
    member_of: ["Member of", "Members"], subgroup_of: ["Part of", "Smaller groups"], renamed_to: ["Later called", "Formerly"],
    founder_of: ["Founded", "Founded by"], supporting_musician_of: ["Plays with", "Supporting musicians"], tribute_to: ["Tribute to", "Tributes"],
    collaboration: ["Collaboration of", "Collaborations"], is_person: ["Is", "Also known as"], spin_off: ["Spun off from", "Spin-offs"],
  };

  function related(p: Schemas["ArtistProfile"]): [string, Schemas["RelationDto"][]][] {
    const named = p.relations.map((r) => [RELATIONS[r.kind][r.outgoing ? 0 : 1], r] as const);
    return [...new Set(named.map(([name]) => name))].map((name) => [name, named.filter(([n]) => n === name).map(([, r]) => r)]);
  }
</script>

<Load load={() => profile(id)}>
  {#snippet children(a)}
    {@const mine = cards(a.groups)}
    {@const all = sorts.arrange<Card | Elsewhere>("artist", prefs.ownedOnly ? mine : [...mine, ...elsewhere], (x) => ({ title: x.title, year: x.year, added: x.added }))}
    {#snippet head(url: string | null | undefined)}
        {#snippet portrait()}<Cover {url} name={a.name} size={216} round />{/snippet}
        <PageHead title={a.name} picture={portrait}>
          <p class="soft">{[a.disambiguation ?? "", count(mine.length, "album")].filter((x) => x !== "").join(" · ")}</p>
          <Stars {of} title={a.name} />
          {#snippet acts()}
            <button type="button" class="go" onclick={() => { notices.attempt(play(all.filter((x) => "id" in x), false)); }}><Icon name="play" fill />Play</button>
            <button type="button" class="quiet" onclick={() => { notices.attempt(play(all.filter((x) => "id" in x), true)); }}><Icon name="shuffle" />Shuffle</button>
            <Heart {of} title={a.name} />
            <KeepHere kind="artist" {id} title={a.name} />
            <button type="button" class="round" aria-label="More about {a.name}" onclick={(e) => { openMenu(e, { kind: "artist", artist: { id, name: a.name } }); }}><Icon name="more" /></button>
          {/snippet}
          {#snippet views()}
            <OwnedOnly />
            <SortBy view="artist" />
          {/snippet}
        </PageHead>
    {/snippet}
    <!-- The name and the buttons don't wait for the picture's address. -->
    <Load load={() => artistInfo(id).catch(() => undefined)}>
      {#snippet meanwhile()}{@render head(undefined)}{/snippet}
      {#snippet children(info)}{@render head(info?.picture?.url)}{/snippet}
    </Load>
    {#each SHELVES as title, n (title)}
      {@const here = all.filter((x) => x.shelf === n)}
      {#if here.length > 0}
        {#if here.length < all.length || n > 0}<h2>{title}</h2>{/if}
        <div class="grid">
          {#each here as x ("id" in x ? x.id : href(x.to))}{#if "id" in x}<AlbumCard album={x} owned={elsewhere.length > 0 && !prefs.ownedOnly} note={x.artist === a.name ? String(x.year ?? "") : [x.year, x.artist].filter((y) => y !== null).join(" · ")} />{:else}<FoundOne card={x} />{/if}{/each}
        </div>
      {/if}
    {/each}
    {#if a.relations.length > 0}
      <dl>
        {#each related(a) as [name, who] (name)}
          <dt>{name}</dt><dd>{#each who as r, i (i)}{i > 0 ? ", " : ""}<a href={href({ page: "artist", id: r.artist })}>{r.name}</a>{/each}</dd>
        {/each}
      </dl>
    {/if}
    <Load extra load={() => artistInfo(id)}>{#snippet children(info)}<About {info} />{/snippet}</Load>
  {/snippet}
</Load>

<style>
  .soft,
  dt {
    color: var(--ink-soft);
  }
  h2 {
    padding: 12px 28px;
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
    h2,
    dl {
      padding-inline: 18px;
    }
  }
</style>
