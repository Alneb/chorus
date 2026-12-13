<script lang="ts">
  import { playlists } from "../lib/data";
  import { count } from "../lib/format";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { href } from "../lib/router.svelte";
  import { newPlaylist } from "../lib/ui/actions";
  import Icon from "../lib/ui/Icon.svelte";
  import LibraryHead from "../lib/ui/LibraryHead.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PlaylistPicture from "../lib/ui/PlaylistPicture.svelte";
</script>

<LibraryHead page="playlists">
  <button type="button" class="quiet" onclick={() => { notices.attempt(newPlaylist()); }}><Icon name="plus" />New playlist</button>
</LibraryHead>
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
