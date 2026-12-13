<script lang="ts">
  import { playlists, type Playlist } from "../lib/data";
  import { count, day } from "../lib/format";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { deletedImports, eraseFolder, folderPath, newFolder, renameFolder, restore, type Folder } from "../lib/playlists";
  import { href } from "../lib/router.svelte";
  import { newPlaylist } from "../lib/ui/actions";
  import { ask } from "../lib/ui/ask.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import PlaylistPicture from "../lib/ui/PlaylistPicture.svelte";
  import SortBy from "../lib/ui/SortBy.svelte";
  import { arranged, type Choice } from "../lib/view";

  let choice: Choice = $state.raw({ by: "title", reversed: false });
  const keys = (p: Playlist): { title: string; owner: string; songs: number } => ({ title: p.name, owner: p.owner, songs: p.entries });

  const load = $derived.by(() => {
    void changes.playlists;
    return () => playlists();
  });

  async function askFolder(parent: Folder["id"] | null = null): Promise<void> {
    const name = await ask.name({ title: "New folder", action: "Create", name: "My folder" });
    if (name !== undefined) await newFolder(name, parent);
  }

  async function askName(f: Folder): Promise<void> {
    const name = await ask.name({ title: "Rename folder", action: "Rename", name: f.name });
    if (name !== undefined && name !== f.name) await renameFolder(f.id, name);
  }

  async function askErase(f: Folder): Promise<void> {
    const text = `Only the folder “${f.name}” goes. Its playlists move one level up.`;
    if (await ask.sure({ title: "Delete this folder?", text, action: "Delete" })) await eraseFolder(f.id);
  }

  function more(e: MouseEvent, f: Folder): void {
    menu.open(e, [
      { label: "Rename…", icon: "edit", act: () => { notices.attempt(askName(f)); } },
      { label: "New folder inside…", icon: "plus", act: () => { notices.attempt(askFolder(f.id)); } },
      { label: "Delete…", icon: "trash", act: () => { notices.attempt(askErase(f)); } },
    ]);
  }

  async function bringBack(source: string): Promise<void> {
    await restore(source);
    notices.say("It comes back with the next import of its folder.");
  }
</script>

{#snippet cards(lists: readonly Playlist[])}
  <div class="grid">
    {#each arranged(lists, keys, choice) as p (p.id)}
      <a href={href({ page: "playlist", id: p.id })}>
        <PlaylistPicture id={p.id} name={p.name} size={180} />
        <b class="cut">{p.name}</b><small class="cut">{count(p.entries, "song")}{p.access === "owner" ? "" : ` · by ${p.owner}`}</small>
      </a>
    {/each}
  </div>
{/snippet}

<LibraryHead page="playlists">
  <SortBy list="playlists" {choice} change={(c) => { choice = c; }} />
  <button type="button" class="quiet" onclick={() => { notices.attempt(askFolder()); }}>New folder</button>
  <button type="button" class="quiet" onclick={() => { notices.attempt(newPlaylist()); }}><Icon name="plus" />New playlist</button>
</LibraryHead>
<Load {load}>
  {#snippet children(all)}
    {@render cards(all.playlists.filter((p) => !all.folders.some((f) => f.id === p.folder)))}
    {#each all.folders as f (f.id)}
      {@const lists = all.playlists.filter((p) => p.folder === f.id)}
      <h2>{folderPath(all.folders, f.id)} <small>{count(lists.length, "playlist")}</small>
        <button type="button" class="round" aria-label="More about {f.name}" onclick={(e) => { more(e, f); }}><Icon name="more" /></button></h2>
      {@render cards(lists)}
    {/each}
  {/snippet}
</Load>
{#key changes.playlists}
  <Load load={deletedImports}>
    {#snippet children(gone)}
      {#if gone.length > 0}
        <details>
          <summary>Deleted imports <small>{count(gone.length, "playlist")}</small></summary>
          <p>They came from files, and stay away until you want them back.</p>
          <ul>
            {#each gone as d (d.source)}
              <li><b class="cut">{d.name}</b><small>deleted {day(d.deleted_at).toLowerCase()}</small>
                <button type="button" class="quiet small" onclick={() => { notices.attempt(bringBack(d.source)); }}>Let it come back</button></li>
            {/each}
          </ul>
        </details>
      {/if}
    {/snippet}
  </Load>
{/key}

<style>
  b {
    margin-top: 9px;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 6px 28px;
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
    margin: 0;
  }
</style>
