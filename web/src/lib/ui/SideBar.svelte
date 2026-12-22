<script lang="ts">
  import { playlists, type Playlist } from "../data";
  import { changes } from "../changes.svelte";
  import { add, editable, foldersIn, listsWithin, type Folder } from "../playlists";
  import { href, router, type Route } from "../router.svelte";
  import type { Me } from "../session";
  import { curation } from "../curation.svelte";
  import { notices } from "../notices.svelte";
  import { offline } from "../offline.svelte";
  import { choosePlaylistKind, openMenu } from "./actions";
  import { songDrop } from "./drag.svelte";
  import Mark from "./Mark.svelte";
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";
  import Load from "./Load.svelte";
  import { menu } from "./menu.svelte";
  import { yourItems } from "./you";
  import PlaylistPicture from "./PlaylistPicture.svelte";
  import { prefs } from "../prefs.svelte";
  import { standing } from "../standing.svelte";

  const { me }: { me: Me } = $props();

  type Place = [Route, string, IconName];
  const top: Place[] = $derived(offline.away ? [[{ page: "home" }, "On this device", "keep"]] : [
    ...(standing.guest ? [] : [[{ page: "home" }, "Home", "home"] satisfies Place]),
    [{ page: "search" }, "Search", "search"],
    [{ page: "history" }, "History", "history"],
    ...(offline.available ? [[{ page: "device" }, "On this device", "keep"] satisfies Place] : []),
  ]);
  const library: Place[] = $derived(standing.guest ? [[{ page: "loved" }, "Loved songs", "heart"]] : [
    [{ page: "albums" }, "Albums", "albums"],
    [{ page: "artists" }, "Artists", "artists"],
    [{ page: "songs" }, "Songs", "songs"],
    [{ page: "loved" }, "Loved songs", "heart"],
    [{ page: "genres" }, "Genres", "genres"],
    [{ page: "composers" }, "Composers", "composers"],
  ]);
  const keeping: Place[] = $derived(offline.away ? [] : [
    ...(me.curate ? [[{ page: "downloads" }, "Downloads", "down"] satisfies Place, [{ page: "tidy" }, "Tidy up", "tidy"] satisfies Place] : []),
    ...(me.manage ? [[{ page: "server" }, "Server", "server"] satisfies Place] : []),
  ]);
  const PARTS: Partial<Record<Route["page"], readonly Route["page"][]>> = { history: ["stats", "marks", "links"], genres: ["genre"], composers: ["composer"], tidy: ["edit"] };
  /** A place stays lit on the pages inside it. */
  const current = (r: Route): boolean => router.route.page === r.page || (standing.guest && r.page === "search" && router.route.page === "home") || (PARTS[r.page]?.includes(router.route.page) ?? false);
  const lists = $derived.by(() => {
    void changes.playlists;
    return () => playlists();
  });

  /** The playlist filter: open while typing, its words matched in any order. */
  let seeking = $state(false);
  let words = $state("");
  const fold = (s: string): string => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
  const matches = (p: Playlist): boolean => fold(words).split(/\s+/).every((w) => fold(p.name).includes(w));
  /** A folder's name as people write it: `ListenBrainz_recommendations` reads "ListenBrainz recommendations". */
  const shown = (name: string): string => name.replaceAll("_", " ");

  /** Your name opens what is yours: this device, settings, app passwords, signing out. */
  function you(e: MouseEvent): void {
    menu.open(e, yourItems(me, false));
  }
</script>

{#snippet places(all: Place[])}
  {#each all as [route, label, icon] (label)}
    <a class="place" href={href(route)} aria-current={current(route) ? "page" : undefined}>
      <Icon name={icon} />{label}
    </a>
  {/each}
{/snippet}

{#snippet branch(folders: readonly Folder[], all: readonly Playlist[], f: Folder)}
  <details>
    <summary><Icon name="folder" size={18} /><span class="cut">{shown(f.name)}</span><small class="figures">{listsWithin(folders, all, f.id).length}</small></summary>
    <div class="inside">
      {#each foldersIn(folders, f.id).filter((x) => listsWithin(folders, all, x.id).length > 0) as x (x.id)}{@render branch(folders, all, x)}{/each}
      {#each all.filter((p) => p.folder === f.id) as p (p.id)}{@render list(p)}{/each}
    </div>
  </details>
{/snippet}

{#snippet list(p: Playlist)}
  {@const to = href({ page: "playlist", id: p.id })}
  <!-- Songs dropped on a list of one's own join it; a right click gives the playlist's menu. -->
  <a class="list" href={to} aria-current={router.path === to ? "page" : undefined}
    oncontextmenu={(e) => { openMenu(e, { kind: "playlist", playlist: p }); }}
    {@attach songDrop((tracks) => { notices.attempt(add(p, tracks)); }, editable(p))}>
    <span class="pic"><PlaylistPicture id={p.id} name={p.name} size={32} /></span>
    <span class="cut">{p.name}</span>
  </a>
{/snippet}

<nav class="side" aria-label="Places">
  <a class="brand" href="/"><Mark size={31} />chorus</a>
  {@render places(top)}
  {#if !offline.away}
    <h2>{standing.guest ? "Yours" : "Your library"}</h2>
    {@render places(library)}
  {/if}
  <div class="over">
    <h2><a href="/playlists">Playlists</a></h2>
    <span class="tools">
      <button type="button" class="round" aria-label="Find a playlist" aria-pressed={seeking} onclick={() => { seeking = !seeking; words = ""; }}><Icon name="search" size={17} /></button>
      <button type="button" class="round" aria-label={prefs.playlistFolders ? "Show as one list" : "Show in folders"} title={prefs.playlistFolders ? "Show as one list" : "Show in folders"} onclick={() => { prefs.playlistFolders = !prefs.playlistFolders; }}><Icon name={prefs.playlistFolders ? "list" : "folder"} size={17} /></button>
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
        {#if words.trim() !== "" || !prefs.playlistFolders}
          {#each all.playlists.filter(matches).toSorted((a, b) => a.name.localeCompare(b.name)) as p (p.id)}{@render list(p)}{:else}<p><small>No playlist is called that.</small></p>{/each}
        {:else}
        {#each foldersIn(all.folders, null).filter((f) => listsWithin(all.folders, all.playlists, f.id).length > 0) as f (f.id)}{@render branch(all.folders, all.playlists, f)}{/each}
        {#each all.playlists.filter((p) => !all.folders.some((f) => f.id === p.folder)) as p (p.id)}{@render list(p)}{/each}
        {/if}
        {#if all.playlists.length === 0}<p><small>None yet. Make one with the plus above.</small></p>{/if}
      {/snippet}
    </Load>
  </div>
  <!-- Looking after things: rarely wanted, so it takes one line. -->
  <div class="foot">
    <button type="button" class="you" aria-haspopup="menu" onclick={you}><span class="cut">{me.user}</span></button>
    {#each keeping as [route, label, icon] (label)}
      {@const open = route.page === "tidy" ? curation.open : 0}
      <a class="round" href={href(route)} aria-label={open > 0 ? `${label}, ${open.toLocaleString()} to look at` : label} title={open > 0 ? `${label} (${open.toLocaleString()})` : label} aria-current={current(route) ? "page" : undefined}><Icon name={icon} size={19} />{#if open > 0}<i></i>{/if}</a>
    {/each}
    <a class="round" href="/settings" aria-label="Settings" title="Settings" aria-current={router.route.page === "settings" ? "page" : undefined}><Icon name="settings" size={19} /></a>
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
    align-items: end;
    justify-content: space-between;
  }
  .over .round {
    width: 30px;
    height: 30px;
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
  .list[aria-current],
  .foot [aria-current] {
    background: color-mix(in oklab, var(--ink) 13%, transparent);
    color: var(--ink);
    font-weight: 700;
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
  .foot {
    display: flex;
    align-items: center;
    flex: none;
    margin-top: 6px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  .foot .round {
    position: relative;
    width: 34px;
    height: 34px;
  }
  .foot i {
    position: absolute;
    top: 5px;
    right: 5px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
  }
  .you {
    flex: 1;
    min-height: 34px;
    padding: 0 10px;
    border-radius: var(--radius-control);
    font-weight: 650;
  }
  .you:hover {
    background: var(--hover);
  }
</style>
