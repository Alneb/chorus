<script lang="ts">
  import { playlists } from "../lib/data";
  import { count } from "../lib/format";
  import { changes } from "../lib/changes.svelte";
  import { href } from "../lib/router.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PlaylistPicture from "../lib/ui/PlaylistPicture.svelte";
</script>

<LibraryHead page="playlists" />
{#key changes.playlists}
  <Load load={() => playlists()}>
    {#snippet children(all)}
      <div class="grid">
        {#each all.playlists as p (p.id)}
          <a href={href({ page: "playlist", id: p.id })}>
            <PlaylistPicture id={p.id} name={p.name} size={180} />
            <b class="cut">{p.name}</b><small>{count(p.entries, "song")}</small>
          </a>
        {/each}
      </div>
    {/snippet}
  </Load>
{/key}

<style>
  b {
    margin-top: 9px;
  }
</style>
