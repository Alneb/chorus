<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { album, artist, learn, type Album } from "../lib/data";
  import { count } from "../lib/format";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import AlbumCard from "../lib/ui/AlbumCard.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { arranged, type Choice } from "../lib/view";
  const { id }: { id: Schemas["ArtistUid"] } = $props();

  let choice: Choice = $state.raw({ by: "year", reversed: false });

  async function play(albums: readonly Album[], shuffled: boolean): Promise<void> {
    const pages = await Promise.all(albums.map((a) => album(a.id)));
    const tracks = pages.flatMap((p) => p.tracks);
    learn(tracks);
    const ids = tracks.map((t) => t.id);
    if (shuffled) player.shuffle({ kind: "artist", id }, ids);
    else player.play({ kind: "artist", id }, ids);
  }
</script>

<Load load={() => artist(id)}>
  {#snippet children({ artist: a, albums: all })}
    {@const albums = arranged(all, (x) => ({ title: x.name, year: x.year ?? null, songs: x.track_count }), choice)}
    <PageHead title={a.name}>
      <p class="soft">{count(albums.length, "album")}</p>
      {#snippet acts()}
        <button type="button" class="go" onclick={() => { notices.attempt(play(albums, false)); }}><Icon name="play" fill />Play</button>
        <button type="button" class="quiet" onclick={() => { notices.attempt(play(albums, true)); }}><Icon name="shuffle" />Shuffle</button>
        <SortBy list="artist" {choice} change={(c) => { choice = c; }} without={["added"]} />
      {/snippet}
    </PageHead>
    <div class="grid">
      {#each albums as x (x.id)}<AlbumCard album={x} note={x.year === null || x.year === undefined ? x.artist : String(x.year)} />{/each}
    </div>
  {/snippet}
</Load>

<style>
  .soft {
    color: var(--ink-soft);
  }
</style>
