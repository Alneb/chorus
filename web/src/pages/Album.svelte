<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { curation } from "../lib/curation.svelte";
  import { album, artist, edition, fullAlbum, groupInfo, type Track } from "../lib/data";
  import { count, span } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { downloadAlbum, saveAlbum } from "../lib/found";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { markItems, songMenu } from "../lib/ui/actions";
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
  const { id }: { id: Schemas["ReleaseUid"] } = $props();

  /** Marks are on the album as a whole, whichever edition is open. */
  const whole = async (): Promise<{ kind: "release_group"; id: Schemas["ReleaseGroupUid"] }> => ({ kind: "release_group", id: (await edition(id)).edition.group });
  async function more(e: MouseEvent, tracks: readonly Track[]): Promise<void> {
    const of = await whole();
    songMenu(e, tracks, tracks.length === 1 ? [] : markItems(e, of));
  }
</script>

<Load on={changes.library} load={() => album(id)}>
  {#snippet children({ album: a, tracks })}
    {@const ids = tracks.map((t) => t.id)}
    {@const mixed = tracks.some((t) => t.artist !== a.artist)}
    {@const by = a.artist_id}
    <PageHead title={a.name}>
      {#snippet picture()}<Cover url={a.cover_url} name={a.name} size={216} />{/snippet}
      <p>{#if by === null || by === undefined}{a.artist}{:else}<a href={href({ page: "artist", id: by })}><b>{a.artist}</b></a>{/if}</p>
      <p class="soft">
        {[a.year === null || a.year === undefined ? "" : String(a.year), count(tracks.length, "song"), span(a.duration_ms)].filter((x) => x !== "").join(" · ")}
      </p>
      <Load load={whole}>{#snippet children(of)}<Stars {of} title={a.name} />{/snippet}</Load>
      {#snippet acts()}
        <button type="button" class="go" onclick={() => { player.play({ kind: "album", id }, ids, player.shuffled ? undefined : 0); }}>
          <Icon name="play" fill />Play
        </button>
        <button type="button" class="quiet" onclick={() => { player.shuffle({ kind: "album", id }, ids); }}><Icon name="shuffle" />Shuffle</button>
        <Load load={whole}>{#snippet children(of)}<Heart {of} title={a.name} /><KeepHere kind="album" id={of.id} title={a.name} />{/snippet}</Load>
        <button type="button" class="round" aria-label="More about {a.name}" onclick={(e) => { notices.attempt(more(e, tracks)); }}><Icon name="more" /></button>
      {/snippet}
    </PageHead>
    <SongTable {tracks} numbered columns={mixed ? ["artist", "format"] : ["format"]} play={(i) => { player.play({ kind: "album", id }, ids, i); }} />
    <Load on={changes.library} load={() => fullAlbum(`chorus:${id}`).catch(() => undefined)}>
      {#snippet children(w)}
        {@const missing = w?.tracks.filter((t) => t.play.kind !== "ours") ?? []}
        {#if w !== undefined && missing.length > 0}
          <h2>Also on this album
            {#if w.saving === "looking"}<small role="status">Looking for them…</small>
            {:else}<button type="button" class="quiet small" onclick={() => { notices.attempt(saveAlbum(w.at)); }}>Save the whole album</button>
              {#if curation.allowed}<button type="button" class="quiet small" onclick={() => { notices.attempt(downloadAlbum(w.at)); }}>Download the whole album</button>{/if}{/if}
          </h2>
          <ListedSongs tracks={missing} cover={w.cover_url} />
        {/if}
      {/snippet}
    </Load>
    <Load load={() => edition(id)}>
      {#snippet children(p)}
        <Editions edition={p.edition} />
        <Load load={() => groupInfo(p.edition.group)}>{#snippet children(info)}<About {info} />{/snippet}</Load>
      {/snippet}
    </Load>
    {#if by !== null && by !== undefined}
      <Load load={() => artist(by)}>
        {#snippet children(p)}
          <Shelf title="More by {p.artist.name}" albums={p.albums.filter((x) => x.id !== id)} />
        {/snippet}
      </Load>
    {/if}
  {/snippet}
</Load>

<style>
  h2 {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 14px 28px 8px;
  }
  .soft {
    color: var(--ink-soft);
  }
  a:hover {
    text-decoration: underline;
  }
</style>
