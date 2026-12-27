<script lang="ts">
  import { playlists, type Playlist } from "../data";
  import { changes } from "../changes.svelte";
  import { add, atTop, byMaker, editable, foldersIn, isPinned, listsWithin, type Folder } from "../playlists";
  import { href, router } from "../router.svelte";
  import type { Me } from "../session";
  import { notices } from "../notices.svelte";
  import { offline } from "../offline.svelte";
  import { reportProblem } from "../report";
  import { choosePlaylistKind, openMenu } from "./actions";
  import { songDrop } from "./drag.svelte";
  import Mark from "./Mark.svelte";
  import Icon from "./Icon.svelte";
  import Load from "./Load.svelte";
  import Keeping from "./Keeping.svelte";
  import { current, mainPlaces, PLAYLISTS, sidePlaces, type Place } from "./places";
  import PlaylistPicture from "./PlaylistPicture.svelte";
  import SortBy from "./SortBy.svelte";
  import { playlistsInOrder } from "./sorting.svelte";
  import { prefs } from "../prefs.svelte";
  import { says } from "../search";

  const { me }: { me: Me } = $props();

  const lists = $derived.by(() => {
    void changes.playlists;
    return () => playlists();
  });

  $effect(() => { if (sidePlaces.more.some(([route]) => current(route))) prefs.morePlaces = true; });

  /** The playlist filter: open while typing, its words matched in any order. */
  let seeking = $state(false);
  let words = $state("");
  /** A folder's name as people write it: `ListenBrainz_recommendations` reads "ListenBrainz recommendations". */
  const shown = (name: string): string => name.replaceAll("_", " ");
</script>

{#snippet places(all: readonly Place[])}
  {#each all as [route, label, icon] (label)}
    <a class="place" href={href(route)} aria-current={current(route) ? "page" : undefined}>
      <Icon name={icon} />{label}
    </a>
  {/each}
{/snippet}

{#snippet branch(folders: readonly Folder[], all: readonly Playlist[], f: Folder)}
  {@const holds = listsWithin(folders, all, f.id).some((p) => router.path === href({ page: "playlist", id: p.id }))}
  <!-- It opens for the playlist one is on, and never closes by itself. -->
  <details {@attach holds && ((el) => { el.open = true; })}>
    <summary><Icon name="folder" size={18} /><span class="cut">{shown(f.name)}</span><small class="figures">{listsWithin(folders, all, f.id).length}</small></summary>
    <div class="inside">
      {#each foldersIn(folders, f.id).filter((x) => listsWithin(folders, all, x.id).length > 0) as x (x.id)}{@render branch(folders, all, x)}{/each}
      {#each playlistsInOrder(all.filter((p) => p.folder === f.id)) as p (p.id)}{@render list(p)}{/each}
    </div>
  </details>
{/snippet}

{#snippet list(p: Playlist)}
  {@const to = href({ page: "playlist", id: p.id })}
  <!-- Songs dropped on a list of one's own join it; a right click gives the playlist's menu. -->
  <a class="list" href={to} aria-current={router.path === to ? "page" : undefined}
    oncontextmenu={(e) => { openMenu(e, { kind: "playlist", playlist: p }); }}
    {@attach songDrop((tracks) => { notices.attempt(add(p, tracks)); }, editable(p))}>
    <span class="pic"><PlaylistPicture of={p} name={p.name} size={32} /></span>
    <span class="cut">{p.name}</span>
    {#if isPinned(p)}<span class="pinned" role="img" aria-label="Pinned"><Icon name="pin" size={14} /></span>{/if}
  </a>
{/snippet}

<nav class="side" aria-label="Places">
  <a class="brand" href="/"><Mark size={31} />chorus</a>
  {@render places(mainPlaces())}
  {#if !offline.away}
    <h2>Your library</h2>
    {@render places(sidePlaces.library())}
    <!-- As it was left; whoever comes to a page in it finds it open. -->
    <details class="rest" open={prefs.morePlaces}>
      <summary onclick={(e) => { e.preventDefault(); prefs.morePlaces = !prefs.morePlaces; }}><Icon name="more" />More<span class="turn"><Icon name="forth" size={16} /></span></summary>
      {@render places(sidePlaces.more)}
    </details>
  {/if}
  <div class="over">
    <h2><a href={href(PLAYLISTS[0])} aria-current={current(PLAYLISTS[0]) ? "page" : undefined}>Playlists</a></h2>
    <span class="tools">
      <button type="button" class="round" aria-label="Find a playlist" aria-pressed={seeking} onclick={() => { seeking = !seeking; words = ""; }}><Icon name="search" size={17} /></button>
      <SortBy view="playlists" small />
      <button type="button" class="round" aria-label={prefs.inFolders ? "Show as one list" : "Show in folders"} title={prefs.inFolders ? "Show as one list" : "Show in folders"} onclick={() => { prefs.inFolders = !prefs.inFolders; }}><Icon name={prefs.inFolders ? "list" : "folder"} size={17} /></button>
      <button type="button" class="round" aria-label="New playlist" onclick={choosePlaylistKind}><Icon name="plus" size={18} /></button>
    </span>
  </div>
  {#if seeking}
    <!-- svelte-ignore a11y_autofocus -->
    <input class="field seek" type="search" placeholder="Find a playlist" aria-label="Find a playlist" autofocus bind:value={words} onkeydown={(e) => { if (e.key === "Escape") { seeking = false; words = ""; } }} />
  {/if}
  <div class="lists">
    <Load load={lists} last={playlists.last}>
      {#snippet children(all)}
        {#if words.trim() !== ""}
          {#each playlistsInOrder(all.playlists.filter((p) => says(words, p.name))) as p (p.id)}{@render list(p)}{:else}<p><small>No playlist is called that.</small></p>{/each}
        {:else if !prefs.inFolders}
          {@const { own, made } = byMaker(all.playlists)}
          {#each playlistsInOrder(own) as p (p.id)}{@render list(p)}{/each}
          {#if made.length > 0}
            <details {@attach made.some((p) => router.path === href({ page: "playlist", id: p.id })) && ((el) => { el.open = true; })}>
              <summary><Icon name="mix" size={18} /><span class="cut">Made for you</span><small class="figures">{made.length}</small></summary>
              <div class="inside">{#each playlistsInOrder(made) as p (p.id)}{@render list(p)}{/each}</div>
            </details>
          {/if}
        {:else}
        {#each foldersIn(all.folders, null).filter((f) => listsWithin(all.folders, all.playlists, f.id).length > 0) as f (f.id)}{@render branch(all.folders, all.playlists, f)}{/each}
        {#each playlistsInOrder(atTop(all.folders, all.playlists)) as p (p.id)}{@render list(p)}{/each}
        {/if}
        {#if all.playlists.length === 0}<p><small>None yet. Make one with the plus above.</small></p>{/if}
      {/snippet}
    </Load>
  </div>
  <div class="foot">
    {#if !offline.away}<button type="button" class="report" onclick={() => { notices.attempt(reportProblem()); }}><Icon name="flag" size={16} />Report a problem</button>{/if}
    <Keeping {me} />
  </div>
</nav>

<style>
  .side {
    display: flex;
    flex-direction: column;
    height: 100%;
    padding: 18px 12px 10px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 0 10px 12px;
    font: var(--weight-title) 26px/1 var(--font-title);
    letter-spacing: -0.03em;
  }
  h2 {
    margin: 18px 10px 5px;
    color: var(--ink-soft);
    font-size: 13.5px;
  }
  .over {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 14px 0 4px;
  }
  /* Beside four buttons in a narrow bar. */
  .over h2 {
    margin: 0 0 0 10px;
  }
  .over a:hover,
  .over a[aria-current] {
    color: var(--ink);
  }
  /* The order's button is another component's: it was larger than the others and stood lower. */
  .tools :global(.round) {
    width: 30px;
    height: 30px;
  }
  .turn {
    display: grid;
    margin-left: auto;
    color: var(--ink-soft);
    rotate: 90deg;
  }
  .rest[open] .turn {
    rotate: -90deg;
  }
  .place,
  .list {
    display: flex;
    align-items: center;
    gap: 12px;
    flex: none;
    min-height: 38px;
    padding: 0 10px;
    border-radius: var(--radius-control);
    font-weight: 550;
  }
  .place:hover,
  .list:hover {
    background: var(--hover);
  }
  .place[aria-current],
  .list[aria-current] {
    background: color-mix(in oklab, var(--ink) 13%, transparent);
    color: var(--ink);
    font-weight: 700;
  }
  /* The open playlist's own line says where one is; its place needn't say it too. */
  .side:has(.list[aria-current]) .place[aria-current] {
    background: none;
    font-weight: 550;
  }
  .tools {
    display: flex;
    gap: 2px;
  }
  .seek {
    margin: 4px 6px 6px;
  }
  .lists {
    flex: 1;
    min-height: 60px;
    overflow: auto;
    scrollbar-width: thin;
    scrollbar-color: var(--line) transparent;
  }
  .lists p {
    padding: 4px 10px;
  }
  .list {
    min-height: 42px;
  }
  summary {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 38px;
    padding: 0 10px;
    border-radius: var(--radius-control);
    font-weight: 550;
    list-style: none;
    cursor: pointer;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary:hover {
    background: var(--hover);
  }
  summary small {
    margin-left: auto;
    color: var(--ink-soft);
  }
  .inside {
    margin: 0 0 4px 18px;
    padding-left: 2px;
    border-left: 1px solid var(--line);
  }
  .inside .inside {
    margin-left: 10px;
  }
  .pic {
    flex: none;
    width: 32px;
    --cover-radius: 5px;
  }
  .report {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    min-height: 32px;
    padding: 0 10px;
    border-radius: var(--radius-control);
    color: var(--ink-soft);
    font-size: 13.5px;
    font-weight: 550;
  }
  .report:hover {
    background: var(--hover);
    color: var(--ink);
  }
  .foot {
    margin-top: 6px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
</style>
