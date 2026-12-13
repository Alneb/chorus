<script lang="ts">
  import { playlists, type Playlist } from "../data";
  import { changes } from "../changes.svelte";
  import { foldersIn, listsWithin, type Folder } from "../playlists";
  import { href, router, type Route } from "../router.svelte";
  import type { Me } from "../session";
  import { curation } from "../curation.svelte";
  import { notices } from "../notices.svelte";
  import { newPlaylist } from "./actions";
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";
  import Load from "./Load.svelte";
  import PlaylistPicture from "./PlaylistPicture.svelte";

  const { me }: { me: Me } = $props();

  type Place = [Route, string, IconName];
  const top: Place[] = [
    [{ page: "home" }, "Home", "home"],
    [{ page: "search" }, "Search", "search"],
    [{ page: "discover" }, "Discover", "discover"],
  ];
  const library: Place[] = [
    [{ page: "albums" }, "Albums", "albums"],
    [{ page: "artists" }, "Artists", "artists"],
    [{ page: "songs" }, "Songs", "songs"],
    [{ page: "genres" }, "Genres", "genres"],
    [{ page: "composers" }, "Composers", "composers"],
    [{ page: "history" }, "History", "history"],
  ];
  const keeping: Place[] = $derived([...(me.curate ? [[{ page: "tidy" }, "Tidy up", "tidy"] satisfies Place] : []), ...(me.manage ? [[{ page: "server" }, "Server", "server"] satisfies Place] : [])]);
  const PARTS: Partial<Record<Route["page"], readonly Route["page"][]>> = { history: ["stats", "marks", "links"], genres: ["genre"], composers: ["composer"], tidy: ["edit"] };
  /** A place stays lit on the pages inside it. */
  const current = (r: Route): boolean => router.route.page === r.page || (PARTS[r.page]?.includes(router.route.page) ?? false);
  const lists = $derived.by(() => {
    void changes.playlists;
    return () => playlists();
  });
</script>

{#snippet places(all: Place[])}
  {#each all as [route, label, icon] (label)}
    <a class="place" href={href(route)} aria-current={current(route) ? "page" : undefined}>
      <Icon name={icon} />{label}{#if route.page === "tidy" && curation.open > 0}<span class="figures">{curation.open.toLocaleString()}</span>{/if}
    </a>
  {/each}
{/snippet}

{#snippet branch(folders: readonly Folder[], all: readonly Playlist[], f: Folder)}
  <details>
    <summary><Icon name="folder" size={18} /><span class="cut">{f.name}</span><small class="figures">{listsWithin(folders, all, f.id).length}</small></summary>
    <div class="inside">
      {#each foldersIn(folders, f.id).filter((x) => listsWithin(folders, all, x.id).length > 0) as x (x.id)}{@render branch(folders, all, x)}{/each}
      {#each all.filter((p) => p.folder === f.id) as p (p.id)}{@render list(p)}{/each}
    </div>
  </details>
{/snippet}

{#snippet list(p: Playlist)}
  {@const to = href({ page: "playlist", id: p.id })}
  <a class="list" href={to} aria-current={router.path === to ? "page" : undefined}>
    <span class="pic"><PlaylistPicture id={p.id} name={p.name} size={32} /></span>
    <span class="cut">{p.name}</span>
  </a>
{/snippet}

<nav class="side" aria-label="Places">
  <a class="brand" href="/">chorus</a>
  {@render places(top)}
  <h2>Your library</h2>
  {@render places(library)}
  <div class="over">
    <h2><a href="/playlists">Playlists</a></h2>
    <button type="button" class="round" aria-label="New playlist" onclick={() => { notices.attempt(newPlaylist()); }}><Icon name="plus" size={18} /></button>
  </div>
  <div class="lists">
    <Load load={lists}>
      {#snippet children(all)}
        {#each foldersIn(all.folders, null).filter((f) => listsWithin(all.folders, all.playlists, f.id).length > 0) as f (f.id)}{@render branch(all.folders, all.playlists, f)}{/each}
        {#each all.playlists.filter((p) => !all.folders.some((f) => f.id === p.folder)) as p (p.id)}{@render list(p)}{/each}
        {#if all.playlists.length === 0}<p><small>None yet. Make one with the plus above.</small></p>{/if}
      {/snippet}
    </Load>
  </div>
  {@render places(keeping)}
  <a class="place you" href="/settings" aria-current={router.path === "/settings" ? "page" : undefined}>
    <Icon name="settings" /><span class="cut">{me.user}</span>
  </a>
</nav>

<style>
  .side {
    display: flex;
    flex-direction: column;
    height: 100%;
    padding: 18px 12px 10px;
  }
  .brand {
    padding: 0 10px 12px;
    font: var(--weight-title) 31px/1 var(--font-title);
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
  .place[aria-current] {
    background: var(--fill);
    color: var(--on-fill);
  }
  .list[aria-current] {
    background: color-mix(in oklab, var(--accent) 16%, transparent);
    color: var(--accent);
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
  .you {
    margin-top: 8px;
  }
</style>
