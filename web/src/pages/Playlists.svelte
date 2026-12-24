<script lang="ts">
  import { playlists, type Playlist } from "../lib/data";
  import { count, day } from "../lib/format";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { byMaker, deletedPlaylists, eraseFolder, foldersIn, lateImports, listsWithin, newFolder, renameFolder, restore, tidy, unerase, type DeletedPlaylist, type Folder } from "../lib/playlists";
  import { pathTo, tidying, type Tidying } from "../lib/playlistFolders";
  import { href, router } from "../lib/router.svelte";
  import { choosePlaylistKind, NEW_LISTS } from "../lib/ui/actions";
  import { ask } from "../lib/ui/ask.svelte";
  import FindBox from "../lib/ui/FindBox.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import PlaylistCard from "../lib/ui/PlaylistCard.svelte";
  import Weeklies from "../lib/ui/Weeklies.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { playlistKeys, sorts } from "../lib/ui/sorting.svelte";
  import { prefs } from "../lib/prefs.svelte";
  import { says } from "../lib/search";
  import { standing } from "../lib/standing.svelte";

  /** The folder that is open; without it, the outermost level. */
  const { at }: { at?: Folder["id"] } = $props();
  /** Words of the name, in any order; found in every folder then. */
  let words = $state("");
  const seeking = $derived(words.trim() !== "");

  let folders: readonly Folder[] = $state.raw([]);
  let odd: Tidying<Folder["id"], Playlist["id"]> = $state.raw({ moves: [], gone: [] });
  const load = $derived.by(() => {
    void changes.playlists;
    return async () => {
      const all = await playlists();
      folders = all.folders;
      odd = tidying(all.folders, all.playlists);
      return all;
    };
  });

  async function askFolder(parent: Folder["id"] | null = null): Promise<void> {
    const name = await ask.name({ title: "New folder", action: "Create", name: "My folder" });
    if (name !== undefined) await newFolder(name, parent);
  }

  async function askName(f: Folder): Promise<void> {
    const name = await ask.name({ title: "Rename folder", action: "Rename", name: f.name });
    if (name !== undefined && name !== f.name) await renameFolder(f.id, name);
  }

  async function askTidy(): Promise<void> {
    const text = `The folders imports made for every year and week go, and ${count(odd.moves.length, "playlist")} in them move to one folder for each place they came from. No playlist is lost.`;
    if (await ask.sure({ title: "Tidy the folders?", text, action: "Tidy" })) await tidy(folders, odd);
  }

  async function askErase(f: Folder): Promise<void> {
    const text = `Only the folder “${f.name}” goes. Its playlists move one level up.`;
    if (await ask.sure({ title: "Delete this folder?", text, action: "Delete" })) {
      await eraseFolder(f.id);
      if (at === f.id) router.go(f.parent === null || f.parent === undefined ? { page: "playlists" } : { page: "folder", id: f.parent });
    }
  }

  function more(e: MouseEvent, f: Folder): void {
    menu.open(e, [
      { label: "Rename…", icon: "edit", act: () => { notices.attempt(askName(f)); } },
      { label: "New folder inside…", icon: "plus", act: () => { notices.attempt(askFolder(f.id)); } },
      { label: "Delete…", icon: "trash", act: () => { notices.attempt(askErase(f)); } },
    ]);
  }

  /** One button where there is no room for two (a phone). */
  function make(e: MouseEvent): void {
    menu.open(e, [
      ...(standing.guest ? NEW_LISTS.slice(0, 1) : NEW_LISTS),
      { label: "New folder…", icon: "folder", act: () => { notices.attempt(askFolder(at ?? null)); } },
    ]);
  }

  async function gone() {
    const kept = await deletedPlaylists();
    // A guest imports nothing.
    return { kept, imports: standing.guest ? [] : await lateImports(kept) };
  }

  async function takeBack(d: DeletedPlaylist): Promise<void> {
    await unerase(d.id);
    notices.say(`“${d.name}” is back.`);
  }

  async function bringBack(source: string): Promise<void> {
    await restore(source);
    notices.say("It comes back with the next import of its folder.");
  }
</script>

{#snippet cards(lists: readonly Playlist[])}
  <div class="grid">
    {#each sorts.arrange("playlists", lists, playlistKeys) as p (p.id)}<PlaylistCard playlist={p} />{/each}
  </div>
{/snippet}

<LibraryHead page="playlists" title={folders.find((f) => f.id === at)?.name}>
  <button type="button" class="quiet roomy" onclick={() => { notices.attempt(askFolder(at ?? null)); }}>New folder</button>
  <button type="button" class="quiet roomy" onclick={choosePlaylistKind}><Icon name="plus" />New playlist</button>
  <button type="button" class="quiet narrow" aria-label="New playlist or folder" onclick={make}><Icon name="plus" />New</button>
</LibraryHead>
<div class="over">
  <FindBox bind:words what="playlists" />
  <SortBy view="playlists" />
  {#if at === undefined && folders.length > 0}
    <button type="button" class="quiet small" aria-pressed={prefs.inFolders} onclick={() => { prefs.inFolders = !prefs.inFolders; }}><Icon name="folder" size={17} />Folders</button>
    {#if prefs.inFolders && odd.gone.length > 0}<button type="button" class="quiet small" onclick={() => { notices.attempt(askTidy()); }}>Tidy folders</button>{/if}
  {/if}
</div>
<Load {load} last={playlists.last}>
  {#snippet children(all)}
    {@const flat = at === undefined && !prefs.inFolders}
    {@const parts = byMaker(all.playlists)}
    {@const here = flat ? parts.own : at === undefined ? all.playlists.filter((p) => !all.folders.some((f) => f.id === p.folder)) : all.playlists.filter((p) => p.folder === at)}
    {@const inner = flat ? [] : foldersIn(all.folders, at ?? null)}
    {#if seeking}
      {@const found = all.playlists.filter((p) => says(words, p.name))}
      {@render cards(found)}
      {#if found.length === 0}<p class="none">No playlist is called that.</p>{/if}
    {:else}
    {#if at !== undefined}
      <nav aria-label="Folders"><a href="/playlists">Playlists</a>{#each pathTo(all.folders, at) as f (f.id)}<span>/</span><a href={href({ page: "folder", id: f.id })} aria-current={f.id === at ? "page" : undefined}>{f.name}</a>{/each}</nav>
    {/if}
    {#if inner.length > 0}
      <ul class="folders">
        {#each inner as f (f.id)}
          <li oncontextmenu={(e) => { more(e, f); }}><a href={href({ page: "folder", id: f.id })}><Icon name="folder" /><span><b class="cut">{f.name}</b><small>{count(listsWithin(all.folders, all.playlists, f.id).length, "playlist")}</small></span></a>
            <button type="button" class="round" aria-label="More about {f.name}" onclick={(e) => { more(e, f); }}><Icon name="more" /></button></li>
        {/each}
      </ul>
    {/if}
    {@render cards(here)}
    {#if at === undefined && !standing.guest}
      <h2 class="made">Made for you</h2>
      <Weeklies />
      {#if flat}{@render cards(parts.made)}{/if}
    {/if}
    {#if here.length === 0 && inner.length === 0}<p class="none">{at !== undefined ? "Nothing in this folder yet. A playlist’s menu has “Put in a folder…”." : "No playlists yet. Make one here, or press “Add to a playlist…” in the menu of a song or an album."}</p>
      {#if at === undefined}<p class="none"><button type="button" class="go" onclick={choosePlaylistKind}><Icon name="plus" />New playlist</button></p>{/if}{/if}
    {/if}
  {/snippet}
</Load>
<Load on={changes.playlists} load={gone}>
  {#snippet children({ kept, imports })}
    {#if kept.length > 0}
      <details>
        <summary>Deleted playlists <small>{count(kept.length, "playlist")}</small></summary>
        <p>They come back with their songs{standing.guest ? " and" : ","} their order{standing.guest ? "" : " and who they are shared with"}, for 30 days.</p>
        <ul>
          {#each kept as d (d.id)}
            <li><b class="cut">{d.name}</b><small>{count(d.entries, "song")}, deleted {day(d.deleted_at).toLowerCase()}</small>
              <button type="button" class="quiet small" onclick={() => { notices.attempt(takeBack(d)); }}>Bring it back</button></li>
          {/each}
        </ul>
      </details>
    {/if}
    {#if imports.length > 0}
      <details>
        <summary>Deleted imports <small>{count(imports.length, "playlist")}</small></summary>
        <p>They came from files, and stay away until you want them back.</p>
        <ul>
          {#each imports as d (d.source)}
            <li><b class="cut">{d.name}</b><small>deleted {day(d.deleted_at).toLowerCase()}</small>
              <button type="button" class="quiet small" onclick={() => { notices.attempt(bringBack(d.source)); }}>Let it come back</button></li>
          {/each}
        </ul>
      </details>
    {/if}
  {/snippet}
</Load>

<style>
  .over {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 0 28px 16px;
  }
  .over :global(.find) {
    flex: 1;
    min-width: 0;
    max-width: 340px;
  }
  nav {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    padding: 0 28px 12px;
    color: var(--ink-soft);
  }
  nav [aria-current] {
    color: var(--ink);
    font-weight: 600;
  }
  .folders {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 10px;
    padding: 4px 28px 18px;
  }
  .folders li {
    gap: 0;
    min-height: 60px;
    padding-right: 8px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
  }
  .folders li:hover {
    background: var(--hover);
  }
  .folders a {
    display: flex;
    flex: 1;
    gap: 14px;
    align-items: center;
    min-width: 0;
    padding: 10px 14px;
  }
  .folders span {
    display: grid;
    min-width: 0;
  }
  .none {
    padding: 0 28px 28px;
    color: var(--ink-soft);
  }
  .made {
    padding: 0 28px 12px;
  }
  details {
    padding: 10px 28px 28px;
  }
  summary {
    font-weight: 600;
    cursor: pointer;
  }
  details p {
    margin: 8px 0;
    color: var(--ink-soft);
  }
  li {
    display: flex;
    gap: 14px;
    align-items: center;
    min-height: 46px;
    border-bottom: 1px solid var(--line);
  }
  li b {
    flex: 1;
  }
  .narrow {
    display: none;
  }
  @media (max-width: 720px) {
    .over {
      padding: 0 18px 14px;
    }
    nav,
    .folders,
    .none,
    .made,
    details {
      padding-inline: 18px;
    }
    .roomy {
      display: none;
    }
    .narrow {
      display: inline-flex;
    }
  }
</style>
