<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { album, artist, edition, fullAlbum, groupInfo, messageOf, Refused, type Track } from "../lib/data";
  import { discHeads } from "../lib/discs";
  import { count, source, span } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { download, ownable } from "../lib/downloads";
  import { downloadAlbum, onFile, playListed, saveAlbum, type Listed } from "../lib/found";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { openMenu } from "../lib/ui/actions";
  import About from "../lib/ui/About.svelte";
  import BoughtBetter from "../lib/ui/BoughtBetter.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Fetch from "../lib/ui/Fetch.svelte";
  import Editions from "../lib/ui/Editions.svelte";
  import People from "../lib/ui/People.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import ListedSongs from "../lib/ui/ListedSongs.svelte";
  import Load from "../lib/ui/Load.svelte";
  import Notes from "../lib/ui/Notes.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import Stars from "../lib/ui/Stars.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { listedKeys, songKeys, sorts } from "../lib/ui/sorting.svelte";
  const { id }: { id: Schemas["ReleaseUid"] } = $props();

  /** Marks are on the album as a whole, whichever edition is open. */
  const whole = async (): Promise<{ kind: "release_group"; id: Schemas["ReleaseGroupUid"] }> => ({ kind: "release_group", id: (await edition(id)).edition.group });
  /** This device keeps the album as a whole too. */
  let pin: { kind: "album"; id: string } | undefined = $state.raw();
  $effect(() => { void whole().then((of) => { pin = { kind: "album", id: of.id }; }, () => undefined); });
  /** Every song of the album, once known: Play and Shuffle take those that aren't here too. */
  let listed: { of: typeof id; at: string | undefined; tracks: readonly Listed[] } | undefined = $state.raw();
  const known = $derived(listed?.of === id ? listed : undefined);
  const partly = $derived(listed?.of === id && !listed.tracks.every(onFile) ? sorts.arrange("album", listed.tracks, listedKeys) : undefined);
  function start(ids: readonly Track["id"][], shuffled: boolean): void {
    if (partly !== undefined) notices.attempt(playListed(partly, { source: { kind: "album", id }, shuffled }));
    else if (shuffled) player.shuffle({ kind: "album", id }, ids);
    else player.play({ kind: "album", id }, ids, 0);
  }
  /** From one of the rows: the songs that aren't here play in their places too. */
  function from(ids: readonly Track["id"][], i: number): void {
    const at = partly?.findIndex((t) => t.play.kind === "ours" && t.play.track.id === ids[i]) ?? -1;
    if (partly !== undefined && at >= 0) notices.attempt(playListed(partly, { source: { kind: "album", id }, from: at }));
    else player.play({ kind: "album", id }, ids, i);
  }
  /** The whole album, the songs that aren't here included; only what is here when nobody knows more. */
  interface Full { of: typeof id; whole: Schemas["FullAlbumDto"] | undefined; why?: string }
  async function full(): Promise<Full> {
    const of = id;
    try {
      return heard({ of, whole: await fullAlbum(`chorus:${of}`) });
    } catch (e: unknown) {
      return heard({ of, whole: undefined, ...e instanceof Refused && e.gone ? {} : { why: messageOf(e) } });
    }
  }
  /** What it was the last time, until then. */
  async function fullBefore(): Promise<Full | undefined> {
    const of = id;
    const whole = await fullAlbum.last(`chorus:${of}`);
    if (whole === undefined || listed?.of === of) return undefined;
    remembered = of;
    return heard({ of, whole });
  }
  /** The album whose full list was known from the start: its missing songs stand in their places. One
   *  heard of only now gets them below, so no song on screen moves. */
  let remembered: typeof id | undefined = $state();
  function heard(got: Full): Full {
    listed = { of: got.of, at: got.whole?.at, tracks: got.whole?.tracks ?? [] };
    return got;
  }
</script>

<Load on={changes.library} load={() => album(id)} last={() => album.last(id)}>
  {#snippet children({ album: a, tracks: inOrder })}
    {@const tracks = sorts.arrange("album", inOrder, songKeys)}
    {@const ids = tracks.map((t) => t.id)}
    {@const mixed = tracks.some((t) => t.artist !== a.artist)}
    {@const by = a.artist_id}
    <PageHead title={a.name} cover={a.cover_url ?? null}>
      {#snippet picture()}<Cover url={a.cover_url} name={a.name} size={216} />{/snippet}
      <p class="soft">
        {#if by === null || by === undefined}<b>{a.artist}</b>{:else}<a href={href({ page: "artist", id: by })}><b>{a.artist}</b></a>{/if} ·
        {[a.year === null || a.year === undefined ? "" : String(a.year), partly === undefined ? count(tracks.length, "song") : `${String(partly.filter(onFile).length)} of ${count(partly.length, "song")} here`, span(partly === undefined ? a.duration_ms : partly.reduce((s, t) => s + (t.duration_ms ?? 0), 0))].filter((x) => x !== "").join(" · ")}
      </p>
      <Load extra load={whole}>{#snippet children(of)}<Stars {of} title={a.name} />{/snippet}</Load>
      {#snippet acts()}
        <button type="button" class="go" onclick={() => { start(ids, player.shuffled); }}>
          <Icon name="play" fill />Play
        </button>
        <button type="button" class="quiet" onclick={() => { start(ids, true); }}><Icon name="shuffle" />Shuffle</button>
        <Load extra load={whole}>{#snippet children(of)}<Heart {of} title={a.name} also={partly?.some((t) => t.play.kind !== "ours") === true && known?.at !== undefined ? () => { notices.attempt(saveAlbum(known.at ?? "")); } : undefined} />{/snippet}</Load>
        {#if known?.at !== undefined}
          <Fetch title={a.name} {pin} songs={known.tracks.flatMap((t) => (t.play.kind === "ours" ? [t.play.track.recording] : []))} missing={known.tracks.filter((t) => !onFile(t)).length} start={(format) => downloadAlbum(known.at ?? "", format)} />
        {:else}
          <Fetch title={a.name} {pin} songs={tracks.map((t) => t.recording)} missing={ownable(tracks).length} start={(format) => download(ownable(tracks), format)} />
        {/if}
        <button type="button" class="round" aria-haspopup="menu" aria-label="More about {a.name}" onclick={(e) => { openMenu(e, { kind: "album", album: { id: a.id, name: a.name, artist: a.artist, artist_id: a.artist_id ?? null } }); }}><Icon name="more" /></button>
      {/snippet}
      {#snippet views()}<SortBy view="album" />{/snippet}
    </PageHead>
    <BoughtBetter {id} {tracks} />
    {#snippet here()}<SongTable {tracks} numbered={sorts.usual("album")} columns={mixed ? ["artist", "format"] : ["format"]} play={(i) => { from(ids, i); }} {...sorts.usual("album") ? { discs: discHeads(tracks), playDisc: (disc: number) => { player.play({ kind: "album", id }, tracks.filter((t) => (t.disc ?? 1) === disc).map((t) => t.id), 0); } } : {}} />{/snippet}
    {#snippet asking()}{@render here()}<p class="rest" role="status">Checking whether songs of it are missing here…</p>{/snippet}
    <Load on={changes.library} load={full} last={fullBefore} meanwhile={asking}>
      {#snippet children(got)}
        {@const w = got.of === id ? got.whole : undefined}
        {@const missing = w?.tracks.filter((t) => !onFile(t)) ?? []}
        {#if w !== undefined && missing.length > 0 && remembered === id}
          <ListedSongs source={{ kind: "album", id }} tracks={sorts.arrange("album", w.tracks, listedKeys)} discs={sorts.usual("album")} cover={w.cover_url ?? a.cover_url} />
        {:else}
          {@render here()}
        {/if}
        <p class="rest" role="status">
          {#if w === undefined && got.why !== undefined}Whether songs are missing here couldn’t be looked up: {got.why}
          {:else if w === undefined}Nobody could be asked for songs that may be missing here.
          {:else if w.saving === "looking"}Looking for the songs that are missing…
          {:else if missing.length > 0}{count(missing.length, "song")} of it {missing.length === 1 ? "isn’t" : "aren’t"} here, by the list of {source(w.list_from)}.
          {:else if w.list_from === "ours"}This may not be the whole album: these are the songs of it here.
          {:else}Every song of it is here, by the list of {source(w.list_from)}.{/if}
        </p>
        {#if w !== undefined && missing.length > 0 && remembered !== id}
          <ListedSongs source={{ kind: "album", id }} tracks={sorts.arrange("album", w.tracks, listedKeys)} discs={sorts.usual("album")} only={(t) => !onFile(t)} cover={w.cover_url ?? a.cover_url} />
        {/if}
      {/snippet}
    </Load>
    <People release={id} />
    <Load extra load={() => edition(id)} last={() => edition.last(id)}>
      {#snippet children(p)}
        <Editions edition={p.edition} />
        <Load extra load={() => groupInfo(p.edition.group)} last={() => groupInfo.last(p.edition.group)}>{#snippet children(info)}<About {info} name={`${a.artist} ${a.name}`} />{/snippet}</Load>
        <Notes at={`chorus:${id}`} />
      {/snippet}
    </Load>
    {#if by !== null && by !== undefined}
      <Load extra load={() => artist(by)} last={() => artist.last(by)}>
        {#snippet children(p)}
          <Shelf title="More by {p.artist.name}" albums={p.albums.filter((x) => x.id !== id)} />
        {/snippet}
      </Load>
    {/if}
  {/snippet}
</Load>

<style>
  .rest {
    min-height: 40px;
    padding: 8px var(--side) 12px;
    color: var(--ink-soft);
  }
  .soft b {
    color: var(--ink);
  }
  .soft {
    color: var(--ink-soft);
  }
  a:hover {
    text-decoration: underline;
  }
</style>
