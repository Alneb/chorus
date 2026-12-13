<script lang="ts">
  import type { Schemas } from "../lib/api/client";
  import { playlist, type Entry, type Track } from "../lib/data";
  import { count, span } from "../lib/format";
  import { changes } from "../lib/changes.svelte";
  import { player } from "../lib/player";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Quad from "../lib/ui/Quad.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import { arranged, OWN, trackKeys, type Choice } from "../lib/view";
  const { id }: { id: Schemas["PlaylistUid"] } = $props();

  let choice: Choice = $state.raw(OWN);

  /** The songs the library has, in the order chosen; they play in the order shown. */
  function here(entries: readonly Entry[], by: Choice): Track[] {
    const held = entries.flatMap((e) => (e.track ? [{ track: e.track, added: e.added_at }] : []));
    return arranged(held, ({ track, added }) => ({ ...trackKeys(track), added }), by).map((e) => e.track);
  }
</script>

{#key changes.playlists}
  <Load load={() => playlist(id)}>
    {#snippet children({ playlist: p, entries, members })}
      {@const tracks = here(entries, choice)}
      {@const ids = tracks.map((t) => t.id)}
      {@const missing = entries.filter((e) => !e.track)}
      <PageHead title={p.name}>
        {#snippet picture()}<Quad {tracks} name={p.name} size={216} />{/snippet}
        <p class="soft">
          {count(entries.length, "song")} · {span(tracks.reduce((s, t) => s + (t.duration_ms ?? 0), 0))}{#if p.access !== "owner"} · by {p.owner}{/if}{#if members.length > 0} · shared with {count(members.length, "person", "people")}{/if}
        </p>
        {#snippet acts()}
          <button type="button" class="go" disabled={ids.length === 0} onclick={() => { player.play({ kind: "playlist", id }, ids, player.shuffled ? undefined : 0); }}>
            <Icon name="play" fill />Play
          </button>
          <button type="button" class="quiet" disabled={ids.length === 0} onclick={() => { player.shuffle({ kind: "playlist", id }, ids); }}>
            <Icon name="shuffle" />Shuffle
          </button>
          <SortBy list="playlist" {choice} change={(c) => { choice = c; }} />
        {/snippet}
      </PageHead>
      <SongTable {tracks} columns={["cover", "album", "year", "format"]} play={(i) => { player.play({ kind: "playlist", id }, ids, i); }} />
      {#if missing.length > 0}
        <section>
          <h2>Not in your library <small>{count(missing.length, "song")}</small></h2>
          <ul>
            {#each missing.slice(0, 200) as e (e.id)}
              <li><b class="cut">{e.hints.title ?? "Unnamed"}</b><small class="cut">{e.hints.artist ?? ""}</small></li>
            {/each}
          </ul>
        </section>
      {/if}
    {/snippet}
  </Load>
{/key}

<style>
  .soft {
    color: var(--ink-soft);
  }
  section {
    padding: 8px 28px 28px;
  }
  li {
    padding: 7px 0;
    border-bottom: 1px solid var(--line);
  }
</style>
