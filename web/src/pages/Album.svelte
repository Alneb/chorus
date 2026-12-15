<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { curation } from "../lib/curation.svelte";
  import { album, artist, edition, fullAlbum, groupInfo, type Track } from "../lib/data";
  import { FORMAT_ORDER, formatOf } from "../lib/downloads";
  import { count, span } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { downloadAlbum, onFile, playListed, saveAlbum, type Listed } from "../lib/found";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { openMenu } from "../lib/ui/actions";
  import KeepHere from "../lib/ui/KeepHere.svelte";
  import About from "../lib/ui/About.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Editions from "../lib/ui/Editions.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import ListedSongs from "../lib/ui/ListedSongs.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import Stars from "../lib/ui/Stars.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { sorts } from "../lib/ui/sorting.svelte";
  import { trackKeys } from "../lib/view";
  const { id }: { id: Schemas["ReleaseUid"] } = $props();

  /** Marks are on the album as a whole, whichever edition is open. */
  const whole = async (): Promise<{ kind: "release_group"; id: Schemas["ReleaseGroupUid"] }> => ({ kind: "release_group", id: (await edition(id)).edition.group });
  /** Every song of the album, once known: Play and Shuffle take those that aren't here too. */
  let listed: { of: typeof id; tracks: readonly Listed[] } | undefined = $state.raw();
  let format: Schemas["DownloadFormat"] | "default" = $state("default");
  const partly = $derived(listed?.of === id && !listed.tracks.every(onFile) ? listed.tracks : undefined);
  function start(ids: readonly Track["id"][], shuffled: boolean): void {
    if (partly !== undefined) notices.attempt(playListed(partly, shuffled));
    else if (shuffled) player.shuffle({ kind: "album", id }, ids);
    else player.play({ kind: "album", id }, ids, 0);
  }
  /** The whole album, the songs that aren't here included; only what is here when nobody knows more. */
  async function full(): Promise<{ of: typeof id; whole: Schemas["FullAlbumDto"] | undefined }> {
    const of = id;
    const got = { of, whole: await fullAlbum(`chorus:${of}`).catch(() => undefined) };
    listed = { of, tracks: got.whole?.tracks ?? [] };
    return got;
  }
</script>

<Load on={changes.library} load={() => album(id)}>
  {#snippet children({ album: a, tracks: inOrder })}
    {@const tracks = sorts.arrange("album", inOrder, trackKeys)}
    {@const ids = tracks.map((t) => t.id)}
    {@const mixed = tracks.some((t) => t.artist !== a.artist)}
    {@const by = a.artist_id}
    <PageHead title={a.name}>
      {#snippet picture()}<Cover url={a.cover_url} name={a.name} size={216} />{/snippet}
      <p>{#if by === null || by === undefined}{a.artist}{:else}<a href={href({ page: "artist", id: by })}><b>{a.artist}</b></a>{/if}</p>
      <p class="soft">
        {[a.year === null || a.year === undefined ? "" : String(a.year), partly === undefined ? count(tracks.length, "song") : `${String(partly.filter(onFile).length)} of ${count(partly.length, "song")} here`, span(a.duration_ms)].filter((x) => x !== "").join(" · ")}
      </p>
      <Load extra load={whole}>{#snippet children(of)}<Stars {of} title={a.name} />{/snippet}</Load>
      {#snippet acts()}
        <button type="button" class="go" onclick={() => { start(ids, player.shuffled); }}>
          <Icon name="play" fill />Play
        </button>
        <button type="button" class="quiet" onclick={() => { start(ids, true); }}><Icon name="shuffle" />Shuffle</button>
        <Load extra load={whole}>{#snippet children(of)}<Heart {of} title={a.name} /><KeepHere kind="album" id={of.id} title={a.name} />{/snippet}</Load>
        <button type="button" class="round" aria-label="More about {a.name}" onclick={(e) => { openMenu(e, { kind: "album", album: { id: a.id, name: a.name, artist: a.artist, artist_id: a.artist_id ?? null } }); }}><Icon name="more" /></button>
      {/snippet}
      {#snippet views()}<SortBy view="album" />{/snippet}
    </PageHead>
    {#snippet here()}<SongTable {tracks} numbered={sorts.usual("album")} columns={mixed ? ["artist", "format"] : ["format"]} play={(i) => { player.play({ kind: "album", id }, ids, i); }} />{/snippet}
    <Load on={changes.library} load={full} meanwhile={here}>
      {#snippet children(got)}
        {@const w = got.of === id ? got.whole : undefined}
        {@const missing = w?.tracks.filter((t) => !onFile(t)).length ?? 0}
        {#if w === undefined || missing === 0}
          {@render here()}
        {:else}
          <p class="rest">
            {#if w.saving === "looking"}<small role="status">Looking for the songs that are missing…</small>
            {:else}<button type="button" class="quiet small" onclick={() => { notices.attempt(saveAlbum(w.at)); }}>Save the whole album</button>
              {#if curation.allowed}
                <select class="field small" aria-label="Format for the downloaded songs" bind:value={format}>
                  <option value="default">Server default format</option>
                  {#each FORMAT_ORDER as f (f)}<option value={f}>{formatOf(f).name}</option>{/each}
                </select>
                <button type="button" class="quiet small" title={format === "default" ? "Uses the server's download format" : formatOf(format).cost} onclick={() => { notices.attempt(downloadAlbum(w.at, format === "default" ? undefined : format)); }}>Download the rest ({missing})</button>
              {/if}{/if}
          </p>
          <ListedSongs tracks={w.tracks} cover={w.cover_url ?? a.cover_url} />
        {/if}
      {/snippet}
    </Load>
    <Load extra load={() => edition(id)}>
      {#snippet children(p)}
        <Editions edition={p.edition} />
        <Load extra load={() => groupInfo(p.edition.group)}>{#snippet children(info)}<About {info} />{/snippet}</Load>
      {/snippet}
    </Load>
    {#if by !== null && by !== undefined}
      <Load extra load={() => artist(by)}>
        {#snippet children(p)}
          <Shelf title="More by {p.artist.name}" albums={p.albums.filter((x) => x.id !== id)} />
        {/snippet}
      </Load>
    {/if}
  {/snippet}
</Load>

<style>
  .rest {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    padding: 0 28px 12px;
  }
  .rest .small {
    max-width: 260px;
  }
  .soft {
    color: var(--ink-soft);
  }
  a:hover {
    text-decoration: underline;
  }
</style>
