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
  import { router } from "../lib/router.svelte";
  import { hasWords } from "../lib/search";
  import { isGap, type Gap } from "../lib/ui/gap";
  import FindBox, { LONG } from "../lib/ui/FindBox.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import OwnedOnly from "../lib/ui/OwnedOnly.svelte";
  import SongTable from "../lib/ui/SongTable.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { songKeys, sorts } from "../lib/ui/sorting.svelte";
  import { words as typedIn } from "../lib/ui/words.svelte";

  let words = $state("");
  const finding = $derived(words.trim() !== "");
  const only = $derived(prefs.ownedOnly && !standing.guest);

  const search = (words: string): void => {
    typedIn.type(words);
    router.go({ page: "search" });
  };

  /** Newest first. What was loved by name only stands in its place too, and is searched for with a press. */
  async function loved(): Promise<(Track | Gap)[]> {
    const likes = must(await api.GET("/api/likes", { params: { query: { limit: 10_000 } } })).filter((l) => l.feeling === "love");
    return likes.flatMap((l, i): (Track | Gap)[] => {
      const track = trackOf(l.song);
      if (track !== undefined) return [track];
      const title = l.title ?? "";
      const artist = l.artist ?? "";
      const play = (): void => { search(`${title} ${artist}`); };
      return title === "" ? [] : [{ gap: true, id: `named ${i}`, title, artist, album: l.release ?? "", duration_ms: null, why: "Can’t be played yet, press to search for it", busy: false, play }];
    });
  }

  /** In the order chosen; what has only a name comes last in any but the usual one. */
  function arranged(all: readonly (Track | Gap)[]): (Track | Gap)[] {
    if (sorts.usual("loved")) return only ? all.filter((t) => !isGap(t) && streams(t) === undefined) : [...all];
    const songs = all.filter((t): t is Track => !isGap(t));
    return [...sorts.arrange("loved", only ? songs.filter((t) => streams(t) === undefined) : songs, songKeys), ...only ? [] : all.filter(isGap)];
  }

  const songsOf = (rows: readonly (Track | Gap)[]): Track[] => rows.filter((t): t is Track => !isGap(t));
</script>

<LibraryHead page="loved">
  <OwnedOnly />
  <SortBy view="loved" />
</LibraryHead>
<Load waiting="Loading…" on={`${String(changes.library)}/${String(changes.likes)}`} load={loved}>
  {#snippet children(all)}
    {@const every = arranged(all)}
    {@const rows = finding ? every.filter((t) => hasWords(words, t)) : every}
    {@const ids = songsOf(rows).map((t) => t.id)}
    {@const named = rows.length - ids.length}
    {#if rows.length > 0 || finding}<p class="acts">
      <button type="button" class="go" disabled={ids.length === 0} onclick={() => { player.play({ kind: "tracks" }, ids, player.shuffled ? undefined : 0); }}><Icon name="play" fill />Play</button>
      <button type="button" class="quiet" disabled={ids.length === 0} onclick={() => { player.shuffle({ kind: "tracks" }, ids); }}><Icon name="shuffle" />Shuffle</button>
      <span class="soft">{count(rows.length, "song")}{named === 0 ? "" : ` · ${named} can’t be played yet`}</span>
      {#if every.length >= LONG || finding}<FindBox bind:words what="loved songs" />{/if}
    </p>{/if}
    {#if rows.length > 0}
      <SongTable tracks={rows} columns={["cover", "album", "format"]} play={(i) => { player.play({ kind: "tracks" }, ids, songsOf(rows.slice(0, i)).length); }} />
    {:else}
      <p class="soft empty">{finding ? "No loved song has those words." : "Love a song with its heart and it shows up here."}</p>
    {/if}
  {/snippet}
</Load>

<style>
  .acts {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 0 var(--side) 12px;
  }
  .soft {
    color: var(--ink-soft);
  }
  .empty {
    padding: 8px var(--side);
  }
  @media (max-width: 720px) {
    .acts {
      padding: 0 var(--side) 12px;
    }
  }
</style>
