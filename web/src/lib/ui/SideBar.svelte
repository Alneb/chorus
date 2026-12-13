<script lang="ts">
  import { playlists, type Playlist } from "../data";
  import { changes } from "../changes.svelte";
  import { folderPath } from "../playlists";
  import { href, router, type Route } from "../router.svelte";
  import { notices } from "../notices.svelte";
  import { newPlaylist } from "./actions";
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";
  import Load from "./Load.svelte";
  import PlaylistPicture from "./PlaylistPicture.svelte";

  const { user }: { user: string } = $props();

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
    [{ page: "history" }, "History", "history"],
  ];
  const lists = $derived.by(() => {
    void changes.playlists;
    return () => playlists();
  });
</script>

{#snippet places(all: Place[])}
  {#each all as [route, label, icon] (label)}
    <a class="place" href={href(route)} aria-current={router.path === href(route) ? "page" : undefined}>
      <Icon name={icon} />{label}
    </a>
  {/each}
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
        {@const inside = (id: string): Playlist[] => all.playlists.filter((p) => p.folder === id)}
        {#each all.folders.filter((f) => inside(f.id).length > 0) as f (f.id)}
          <details>
            <summary><span class="cut">{folderPath(all.folders, f.id)}</span></summary>
            {#each inside(f.id) as p (p.id)}{@render list(p)}{/each}
          </details>
        {/each}
        {#each all.playlists.filter((p) => !all.folders.some((f) => f.id === p.folder)) as p (p.id)}{@render list(p)}{/each}
        {#if all.playlists.length === 0}<p><small>None yet. Make one with the plus above.</small></p>{/if}
      {/snippet}
    </Load>
  </div>
  <a class="place you" href="/settings" aria-current={router.path === "/settings" ? "page" : undefined}>
    <Icon name="settings" /><span class="cut">{user}</span>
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
  details {
    border-radius: var(--radius-control);
  }
  details[open] {
    margin-bottom: 6px;
    background: var(--hover);
  }
  summary {
    min-height: 38px;
    padding: 0 10px;
    line-height: 38px;
    font-weight: 550;
    cursor: pointer;
  }
  summary span {
    display: inline-block;
    max-width: calc(100% - 22px);
    vertical-align: middle;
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
