<script lang="ts">
  // Albums with most of their songs here as files, and the ones they lack.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { fullAlbum, must } from "../../data";
  import { downloadAlbum } from "../../found";
  import { count } from "../../format";
  import { missingSaid } from "../../holes";
  import { notices } from "../../notices.svelte";
  import { want } from "../../wanted";
  import Load from "../Load.svelte";
  import AlbumLine from "./AlbumLine.svelte";
  type Holed = Schemas["HoledAlbumDto"];
  const load = async (): Promise<Holed[]> => must(await api.GET("/api/library/holes"));
  let asked: readonly string[] = $state.raw([]);

  async function fill(a: Holed): Promise<void> {
    asked = [...asked, a.album.id];
    try {
      await downloadAlbum((await fullAlbum(`chorus:${a.album.id}`)).at);
    } catch (e) {
      asked = asked.filter((x) => x !== a.album.id);
      throw e;
    }
  }
</script>

<Load on={changes.library} {load}>
  {#snippet children(albums)}
    {#if albums.length === 0}
      <p>No album here lacks a song, as far as the numbers of its songs tell.</p>
    {:else}
      <ul>
        {#each albums as a (a.album.id)}
          <AlbumLine album={a.album} beside={` · ${a.have} of ${count(a.have + a.holes.length, "song")}`} said="Missing: {missingSaid(a.holes)}">
            {#snippet act()}<span class="acts"><button type="button" class="quiet small" aria-label="Want {a.album.name}" onclick={() => { notices.attempt(want(`chorus:${a.album.id}`)); }}>Want</button><button type="button" class="quiet small" disabled={asked.includes(a.album.id)} aria-label="Download what {a.album.name} lacks" onclick={() => { notices.attempt(fill(a)); }}>{asked.includes(a.album.id) ? "Asked for" : "Download"}</button></span>{/snippet}
          </AlbumLine>
        {/each}
      </ul>
    {/if}
  {/snippet}
</Load>

<style>
  .acts {
    display: flex;
    gap: 6px;
  }
  @media (max-width: 720px) {
    .acts {
      flex-direction: column;
    }
  }
  p {
    color: var(--ink-soft);
  }
</style>
