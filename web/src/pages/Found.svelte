<script lang="ts">
  // An album in full, wherever it is: every song, and one button that saves it.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { fullAlbum } from "../lib/data";
  import { count, source } from "../lib/format";
  import { downloadAlbum, playListed, saveAlbum } from "../lib/found";
  import { curation } from "../lib/curation.svelte";
  import { notices } from "../lib/notices.svelte";
  import { href, router } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import ListedSongs from "../lib/ui/ListedSongs.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  const { at }: { at: string } = $props();

  /** An album the library has some of is one page: the library's, with every song of it. */
  async function load(): Promise<Schemas["FullAlbumDto"]> {
    const a = await fullAlbum(at);
    if (a.ours !== null && a.ours !== undefined) router.instead({ page: "album", id: a.ours });
    return a;
  }
</script>

<Load on={changes.library} {load} waiting="Opening the album…">
  {#snippet children(a)}
    <PageHead title={a.title}>
      {#snippet picture()}<Cover url={a.cover_url} name={a.title} size={216} />{/snippet}
      <p>{#each a.artists as who, i (i)}{i > 0 ? ", " : ""}<a href={href({ page: "found", what: "artist", at: who.at ?? `name:${who.name}` })}><b>{who.name}</b></a>{/each}</p>
      <p class="soft">{[a.date ?? "", a.album_type ?? "", a.label ?? "", count(a.tracks.length, "song")].filter((x) => x !== "").join(" · ")}</p>
      {#if a.saving === "looking"}<p class="soft" role="status">Saved. Looking for the songs that are missing…</p>
      {:else if a.saving === "nothing"}<p class="soft" role="status">None of its songs could be found for sure, so it isn’t saved yet. Choose them below.</p>{/if}
      {#snippet acts()}
        <button type="button" class="go" onclick={() => { notices.attempt(playListed(a.tracks)); }}><Icon name="play" fill />Play</button>
        {#if a.saving !== "looking"}<button type="button" class="quiet" onclick={() => { notices.attempt(saveAlbum(a.at)); }}><Icon name="heart" size={18} />Save album</button>
          {#if curation.allowed}<button type="button" class="quiet" onclick={() => { notices.attempt(downloadAlbum(a.at)); }}><Icon name="down" size={18} />Download album</button>{/if}{/if}
      {/snippet}
    </PageHead>
    <ListedSongs tracks={a.tracks} cover={a.cover_url} />
    <p class="soft foot">{a.complete ? `Song list from ${source(a.list_from)}.` : "There may be more songs than these."}</p>
  {/snippet}
</Load>

<style>
  .soft {
    color: var(--ink-soft);
  }
  .foot {
    padding: 0 28px 24px;
    font-size: var(--size-small);
  }
  p a:hover {
    text-decoration: underline;
  }
</style>
