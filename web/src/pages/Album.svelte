<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { album, artist } from "../lib/data";
  import { count, span } from "../lib/format";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import { songMenu } from "../lib/ui/actions";
  import Cover from "../lib/ui/Cover.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Shelf from "../lib/ui/Shelf.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  const { id }: { id: Schemas["ReleaseUid"] } = $props();
</script>

<Load load={() => album(id)}>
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
      {#snippet acts()}
        <button type="button" class="go" onclick={() => { player.play({ kind: "album", id }, ids, player.shuffled ? undefined : 0); }}>
          <Icon name="play" fill />Play
        </button>
        <button type="button" class="quiet" onclick={() => { player.shuffle({ kind: "album", id }, ids); }}><Icon name="shuffle" />Shuffle</button>
        <button type="button" class="round" aria-label="More about {a.name}" onclick={(e) => { songMenu(e, tracks); }}><Icon name="more" /></button>
      {/snippet}
    </PageHead>
    <SongTable {tracks} numbered columns={mixed ? ["artist", "format"] : ["format"]} play={(i) => { player.play({ kind: "album", id }, ids, i); }} />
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
  .soft {
    color: var(--ink-soft);
  }
  a:hover {
    text-decoration: underline;
  }
</style>
