<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { album, artistInfo, fullArtist, learn, profile, type Album, type Group } from "../lib/data";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { markItems } from "../lib/ui/actions";
  import KeepHere from "../lib/ui/KeepHere.svelte";
  import About from "../lib/ui/About.svelte";
  import AlbumCard from "../lib/ui/AlbumCard.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import Stars from "../lib/ui/Stars.svelte";
  import WholeArtist from "../lib/ui/WholeArtist.svelte";
  import { arranged, type Choice } from "../lib/view";
  const { id }: { id: Schemas["ArtistUid"] } = $props();

  const of = $derived({ kind: "artist", id } as const);
  let choice: Choice = $state.raw({ by: "year", reversed: false });

  type Card = Pick<Album, "id" | "name" | "artist" | "cover_url"> & { year: number | null; added: number | null; shelf: number };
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
        id: edition, name: g.title, artist: g.credit.map((c) => c.credited_as + c.join).join(""),
        cover_url: g.cover_url ?? null, year: g.first_year ?? null, added: g.added_at ?? null, shelf: shelf(g),
      }];
    });
  }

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
    {@const albums = arranged(cards(a.groups), (x) => ({ title: x.name, year: x.year, added: x.added }), choice)}
    <Load load={() => artistInfo(id).catch(() => undefined)}>
      {#snippet children(info)}
        {@const url = info?.picture?.url}
        {#snippet portrait()}<Cover {url} name={a.name} size={216} round />{/snippet}
        <PageHead title={a.name} picture={url === null || url === undefined ? undefined : portrait}>
          <p class="soft">{[a.disambiguation ?? "", count(albums.length, "album")].filter((x) => x !== "").join(" · ")}</p>
          <Stars {of} title={a.name} />
          {#snippet acts()}
            <button type="button" class="go" onclick={() => { notices.attempt(play(albums, false)); }}><Icon name="play" fill />Play</button>
            <button type="button" class="quiet" onclick={() => { notices.attempt(play(albums, true)); }}><Icon name="shuffle" />Shuffle</button>
            <Heart {of} title={a.name} />
            <KeepHere kind="artist" {id} title={a.name} />
            <button type="button" class="round" aria-label="More about {a.name}" onclick={(e) => { menu.open(e, markItems(e, of)); }}><Icon name="more" /></button>
            <SortBy list="artist" {choice} change={(c) => { choice = c; }} without={["songs"]} />
          {/snippet}
        </PageHead>
      {/snippet}
    </Load>
    {#each SHELVES as title, n (title)}
      {@const here = albums.filter((x) => x.shelf === n)}
      {#if here.length > 0}
        {#if here.length < albums.length || n > 0}<h2>{title}</h2>{/if}
        <div class="grid">
          {#each here as x (x.id)}<AlbumCard album={x} note={x.artist === a.name ? String(x.year ?? "") : [x.year, x.artist].filter((y) => y !== null).join(" · ")} />{/each}
        </div>
      {/if}
    {/each}
    <Load load={() => fullArtist(`chorus:${id}`).catch(() => undefined)}>{#snippet children(w)}{#if w !== undefined}<WholeArtist albums={w.albums} missing />{/if}{/snippet}</Load>
    {#if a.relations.length > 0}
      <dl>
        {#each related(a) as [name, who] (name)}
          <dt>{name}</dt><dd>{#each who as r, i (i)}{i > 0 ? ", " : ""}<a href={href({ page: "artist", id: r.artist })}>{r.name}</a>{/each}</dd>
        {/each}
      </dl>
    {/if}
    <Load load={() => artistInfo(id)}>{#snippet children(info)}<About {info} />{/snippet}</Load>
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
