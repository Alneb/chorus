<script lang="ts">
  // Albums with most of their songs here as files, and the ones they lack.
  import { api, type Schemas } from "../../api/client";
  import { changes } from "../../changes.svelte";
  import { fullAlbum, must } from "../../data";
  import { downloadAlbum } from "../../found";
  import { count } from "../../format";
  import { missingSaid } from "../../holes";
  import { notices } from "../../notices.svelte";
  import Cover from "../Cover.svelte";
  import { albumTo, artistTo } from "../links";
  import Load from "../Load.svelte";
  import To from "../To.svelte";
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
          <li>
            <Cover url={a.album.cover_url} name={a.album.name} size={46} />
            <span class="what">
              <b class="cut"><To to={albumTo(a.album.id)}>{a.album.name}</To></b>
              <small class="cut"><To to={artistTo(a.album.artist_id)} artist={a.album.artist}>{a.album.artist}</To> · {a.have} of {count(a.have + a.holes.length, "song")}</small>
              <small>Missing: {missingSaid(a.holes)}</small>
            </span>
            <button type="button" class="quiet small" disabled={asked.includes(a.album.id)} aria-label="Download what {a.album.name} lacks" onclick={() => { notices.attempt(fill(a)); }}>{asked.includes(a.album.id) ? "Asked for" : "Download"}</button>
          </li>
        {/each}
      </ul>
    {/if}
  {/snippet}
</Load>

<style>
  li {
    display: grid;
    grid-template-columns: 46px minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
    padding-block: 8px;
  }
  .what {
    display: grid;
    min-width: 0;
  }
  small,
  p {
    color: var(--ink-soft);
  }
</style>
