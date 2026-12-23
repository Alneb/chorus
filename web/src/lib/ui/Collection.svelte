<script lang="ts" module>
  export type View = "songs" | "albums" | "artists";
</script>

<script lang="ts">
  // Some of the library's songs shown the library's way: as songs, albums or artists, searched and sorted.
  // What was downloaded, on the server and on this device, both look like this (owner, 2026-12-22:
  // "we need to nail downloads on par with the library").
  import type { Track } from "../data";
  import { count } from "../format";
  import { player } from "../player";
  import { href } from "../router.svelte";
  import { hasWords } from "../search";
  import type { SortPlace } from "../sortMemory";
  import { openMenu } from "./actions";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import SongTable from "./SongTable.svelte";

  /** A song whose place on its album isn't known stands after the numbered ones. */
  const UNKNOWN = 1_000_000;
  import SortBy from "./SortBy.svelte";
  import { songKeys, sorts } from "./sorting.svelte";

  interface Props {
    tracks: readonly Track[];
    /** Where the chosen order is remembered. */
    order: Extract<SortPlace, string>;
    /** What these songs are, for the search box: "the downloads". */
    what: string;
  }
  const { tracks, order, what }: Props = $props();

  interface Group { key: string; name: string; under: string; cover: string | null | undefined; to: string | undefined; songs: Track[] }
  const VIEWS: readonly (readonly [View, string])[] = [["songs", "Songs"], ["albums", "Albums"], ["artists", "Artists"]];
  let view: View = $state("songs");
  let words = $state("");
  /** The album or artist whose songs alone are listed; gone from here, all are again. */
  let picked: string | undefined = $state();

  const matching = $derived(tracks.filter((t) => hasWords(words, t)));

  function grouped(songs: readonly Track[], by: Exclude<View, "songs">): Group[] {
    const groups: Partial<Record<string, Group>> = {};
    for (const t of songs) {
      const key = by === "albums" ? t.album_id : (t.artist_id ?? t.artist);
      const to = by === "albums" ? href({ page: "album", id: t.album_id }) : t.artist_id === null || t.artist_id === undefined ? undefined : href({ page: "artist", id: t.artist_id });
      (groups[key] ??= { key, name: by === "albums" ? t.album : t.artist, under: "", cover: t.cover_url, to, songs: [] }).songs.push(t);
    }
    return Object.values(groups)
      .filter((g) => g !== undefined)
      .map((g) => {
        const [one] = g.songs;
        const artist = g.songs.every((t) => t.artist === one?.artist) ? (one?.artist ?? "") : "Various artists";
        return { ...g, under: by === "albums" ? `${artist} · ${count(g.songs.length, "song")}` : count(g.songs.length, "song") };
      })
      .sort((a, b) => a.name.localeCompare(b.name));
  }

  const groups = $derived(view === "songs" ? [] : grouped(matching, view));
  const group = $derived(groups.find((g) => g.key === picked));
  const shown = $derived.by(() => {
    if (group === undefined) return sorts.arrange(order, matching, songKeys);
    return group.songs.toSorted((a, b) => a.album.localeCompare(b.album) || (a.disc ?? 1) - (b.disc ?? 1) || (a.number ?? UNKNOWN) - (b.number ?? UNKNOWN));
  });
  /** Only its songs that are in this list. */
  function more(e: MouseEvent, g: Group): void {
    openMenu(e, { kind: "songs", tracks: g.songs, place: { in: "list" } });
  }

  const listed = $derived(view === "songs" || group !== undefined);
  const ids = $derived(shown.map((t) => t.id));

  function show(v: View): void {
    view = v;
    picked = undefined;
  }
</script>

<div class="acts">
  <button type="button" class="go" disabled={ids.length === 0} onclick={() => { player.play({ kind: "tracks" }, ids, player.shuffled ? undefined : 0); }}><Icon name="play" fill />Play</button>
  <button type="button" class="quiet" disabled={ids.length === 0} onclick={() => { player.shuffle({ kind: "tracks" }, ids); }}><Icon name="shuffle" />Shuffle</button>
  <div class="segments" role="group" aria-label="Show as">
    {#each VIEWS as [v, name] (v)}<button type="button" aria-pressed={v === view} onclick={() => { show(v); }}>{name}</button>{/each}
  </div>
  <input class="field" type="search" placeholder="Search {what}" aria-label="Search {what}" bind:value={words} />
  {#if view === "songs"}<SortBy view={order} />{/if}
</div>

{#if group !== undefined}
  <div class="group">
    <button type="button" class="round" aria-label="Back to all {view}" onclick={() => { picked = undefined; }}><Icon name="back" /></button>
    <h2 class="cut">{group.name}</h2>
    {#if group.to !== undefined}<a class="quiet small" href={group.to}>Open the {view === "albums" ? "album" : "artist"}</a>{/if}
  </div>
{/if}

{#if matching.length === 0}
  <p class="soft">{words === "" ? "No song here." : "No song here has those words."}</p>
{:else if listed}
  <SongTable tracks={shown} play={(i) => { player.play({ kind: "tracks" }, ids, i); }} />
{:else}
  <ul class="grid">
    {#each groups as g (g.key)}
      <li oncontextmenu={(e) => { more(e, g); }}>
        <button type="button" class="open" onclick={() => { picked = g.key; }}>
          <Cover url={g.cover} name={g.name} size={180} round={view === "artists"} />
          <b class="cut">{g.name}</b>
          <small class="cut">{g.under}</small>
        </button>
        <button type="button" class="round dots" aria-label="More about {g.name}" onclick={(e) => { more(e, g); }}><Icon name="more" size={18} /></button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  .acts,
  .group {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    padding: 0 28px 12px;
  }
  .group {
    flex-wrap: nowrap;
  }
  .group h2 {
    flex: 1;
  }
  .field {
    flex: 1 1 180px;
    max-width: 320px;
  }
  li {
    position: relative;
    min-width: 0;
  }
  .open {
    display: block;
    width: 100%;
    text-align: start;
  }
  /* Over the cover's corner: the name keeps its whole line. */
  .dots {
    position: absolute;
    inset: 8px 8px auto auto;
    width: 34px;
    height: 34px;
    background: var(--panel);
    opacity: 0;
  }
  li:hover .dots,
  .dots:focus-visible {
    opacity: 1;
  }
  @media (hover: none) {
    .dots {
      display: none;
    }
  }
  li b {
    margin-top: 9px;
  }
  .soft,
  small {
    color: var(--ink-soft);
  }
  .soft {
    padding: 8px 28px;
  }
  @media (max-width: 720px) {
    .acts,
    .group,
    .soft {
      padding-inline: 18px;
    }
    .segments {
      order: 1;
      flex: 1 1 100%;
    }
  }
</style>
