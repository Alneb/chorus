<script lang="ts">
  // Which files to write tags into: a folder, looked into from the top; an artist or an album, searched; or all.
  import { api, type Schemas } from "../../api/client";
  import { must, search } from "../../data";
  import { count } from "../../format";
  import { tagging } from "../../tagging.svelte";
  import Load from "../Load.svelte";

  let path: readonly string[] = $state.raw([]);
  const at = $derived(path.join("/"));
  const folders = async (under: string): Promise<Schemas["SongFolderDto"][]> => must(await api.GET("/api/song-folders", { params: { query: { under } } }));

  let typed = $state("");
  /** Asked for once the typing rests. */
  let asked = $state("");
  $effect(() => {
    const words = typed.trim();
    const timer = setTimeout(() => { asked = words; }, 250);
    return () => { clearTimeout(timer); };
  });
</script>

<label class="find"><small>An artist or an album</small>
  <input class="field" type="search" placeholder="Search" autocomplete="off" spellcheck="false" bind:value={typed} /></label>
{#if asked !== ""}
  <Load load={() => search(asked)} on={asked}>
    {#snippet children(found)}
      {@const artists = found.artists.slice(0, 6)}
      {@const albums = found.albums.slice(0, 12)}
      {#if artists.length + albums.length === 0}<p>No artist or album of that name.</p>{/if}
      <ul>
        {#each artists as a (a.id)}
          <li><span class="what"><span>{a.name}</span><small>Artist, everything by them</small></span>
            <button type="button" class="quiet small" aria-label="Pick {a.name}" onclick={() => { tagging.files({ kind: "artist", id: a.id }, `Everything by ${a.name}`); }}>Pick</button></li>
        {/each}
        {#each albums as a (a.id)}
          <li><span class="what"><span>{a.name}</span><small>{a.artist}</small></span>
            <button type="button" class="quiet small" aria-label="Pick {a.name}" onclick={() => { tagging.files({ kind: "release", id: a.id }, `${a.name} by ${a.artist}`); }}>Pick</button></li>
        {/each}
      </ul>
    {/snippet}
  </Load>
{:else}
  <h3>Or a folder</h3>
  <nav aria-label="Folder">
    <button type="button" class="quiet small" disabled={path.length === 0} onclick={() => { path = []; }}>All folders</button>
    {#each path as name, i (i)}<span aria-hidden="true">/</span><button type="button" class="quiet small" disabled={i === path.length - 1} onclick={() => { path = path.slice(0, i + 1); }}>{name}</button>{/each}
  </nav>
  {#key at}
    <Load load={() => folders(at)}>
      {#snippet children(here)}
        <ul>
          <li><span class="what"><span>{path.length === 0 ? "Every file of the library" : `Everything in ${path.at(-1) ?? ""}`}</span></span>
            <button type="button" class="quiet small" onclick={() => { if (path.length === 0) tagging.files({ kind: "everything" }, "Every file of the library"); else tagging.files({ kind: "folder", id: at }, `Folder ${at}`); }}>Pick</button></li>
          {#each here as f (f.name)}
            <li><span class="what"><button type="button" class="open" onclick={() => { path = [...path, f.name]; }}>{f.name}</button><small>{count(f.files, "file")}</small></span>
              <button type="button" class="quiet small" aria-label="Pick {f.name}" onclick={() => { const to = [...path, f.name].join("/"); tagging.files({ kind: "folder", id: to }, `Folder ${to}, ${count(f.files, "file")}`); }}>Pick</button></li>
          {/each}
        </ul>
      {/snippet}
    </Load>
  {/key}
{/if}

<style>
  .find {
    display: grid;
    gap: 7px;
    max-width: 420px;
  }
  h3 {
    margin: 18px 0 4px;
  }
  nav {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
  }
  .what {
    overflow-wrap: anywhere;
  }
  .open {
    justify-self: start;
    text-align: start;
  }
  .open:hover {
    text-decoration: underline;
  }
</style>
