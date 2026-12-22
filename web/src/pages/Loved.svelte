<script lang="ts">
  // Every song the user loved, newest first, wherever it is: here as a file, streamed, or loved by
  // name only (a like from ListenBrainz or Last.fm that nothing plays yet). The one list of loved songs
  // the owner asked for (2026-12-13): a loved song that isn't a file here shows here, not under Songs.
  import { api } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must, type Track } from "../lib/data";
  import { count, streams } from "../lib/format";
  import { player } from "../lib/player";
  import { prefs } from "../lib/prefs.svelte";
  import { trackOf } from "../lib/song";
  import { standing } from "../lib/standing.svelte";
  import { hasWords } from "../lib/search";
  import FindBox, { LONG } from "../lib/ui/FindBox.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import OwnedOnly from "../lib/ui/OwnedOnly.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { songKeys, sorts } from "../lib/ui/sorting.svelte";

  let words = $state("");
  const finding = $derived(words.trim() !== "");
  const only = $derived(prefs.ownedOnly && !standing.guest);

  async function loved(): Promise<{ tracks: Track[]; named: { title: string; artist: string }[] }> {
    const likes = must(await api.GET("/api/likes", { params: { query: { limit: 10_000 } } })).filter((l) => l.feeling === "love");
    const tracks = likes.flatMap((l) => trackOf(l.song) ?? []);
    const named = likes.filter((l) => trackOf(l.song) === undefined && (l.title ?? null) !== null).map((l) => ({ title: l.title ?? "", artist: l.artist ?? "" }));
    return { tracks, named };
  }
</script>

<LibraryHead page="loved">
  <OwnedOnly />
  <SortBy view="loved" />
</LibraryHead>
<Load on={changes.library} load={loved}>
  {#snippet children({ tracks: all, named })}
    {@const every = sorts.arrange("loved", only ? all.filter((t) => streams(t) === undefined) : all, songKeys)}
    {@const tracks = finding ? every.filter((t) => hasWords(words, t)) : every}
    {@const ids = tracks.map((t) => t.id)}
    <p class="acts">
      <button type="button" class="go" disabled={ids.length === 0} onclick={() => { player.play({ kind: "tracks" }, ids, player.shuffled ? undefined : 0); }}><Icon name="play" fill />Play</button>
      <button type="button" class="quiet" disabled={ids.length === 0} onclick={() => { player.shuffle({ kind: "tracks" }, ids); }}><Icon name="shuffle" />Shuffle</button>
      <span class="soft">{count(tracks.length, "song")}</span>
      {#if every.length >= LONG || finding}<FindBox bind:words what="loved songs" />{/if}
    </p>
    {#if tracks.length === 0 && finding}
      <p class="soft empty">No loved song has those words.</p>
    {:else if tracks.length === 0 && named.length === 0}
      <p class="soft empty">Love a song with its heart and it shows up here.</p>
    {:else}
      <SongTable {tracks} columns={["cover", "album", "format"]} play={(i) => { player.play({ kind: "tracks" }, ids, i); }} />
    {/if}
    {#if named.length > 0 && !only}
      <section>
        <h2>Loved by name <small>{count(named.length, "song")} no service has been matched to yet</small></h2>
        <ul>{#each named as n, i (i)}<li><b class="cut">{n.title}</b> <span class="soft cut">{n.artist}</span></li>{/each}</ul>
      </section>
    {/if}
  {/snippet}
</Load>

<style>
  .acts {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 0 28px 12px;
  }
  .soft {
    color: var(--ink-soft);
  }
  .empty,
  section {
    padding: 8px 28px;
  }
  h2 small {
    margin-inline-start: 10px;
    font-weight: 450;
  }
  li {
    display: flex;
    gap: 10px;
    min-height: 32px;
    align-items: center;
  }
  @media (max-width: 720px) {
    .acts {
      padding: 0 18px 12px;
    }
    .empty,
    section {
      padding-inline: 18px;
    }
  }
</style>
