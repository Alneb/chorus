<script lang="ts">
  // An album in full, wherever it is: every song, and one button that saves it.
  import type { Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { fullAlbum } from "../lib/data";
  import { count, source } from "../lib/format";
  import { downloadAlbum, onFile, playListed, remembered, saveAlbum } from "../lib/found";
  import { notices } from "../lib/notices.svelte";
  import { href, router } from "../lib/router.svelte";
  import { standing } from "../lib/standing.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Fetch from "../lib/ui/Fetch.svelte";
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

{#snippet meanwhile()}
  {@const card = remembered(at)}
  {#if card === undefined}<p class="soft wait" role="status">Asking for the album’s songs…</p>
  {:else}
    <PageHead title={card.title}>
      {#snippet picture()}<Cover url={card.cover} name={card.title} size={216} />{/snippet}
      <p class="soft">{card.note}</p>
      <p class="soft" role="status">Asking for its songs…</p>
    </PageHead>
  {/if}
{/snippet}
<Load on={changes.library} {load} last={() => fullAlbum.last(at)} {meanwhile}>
  {#snippet children(a)}
    <PageHead title={a.title}>
      {#snippet picture()}<Cover url={a.cover_url} name={a.title} size={216} />{/snippet}
      <p>{#each a.artists as who, i (i)}{i > 0 ? ", " : ""}<a href={href({ page: "found", what: "artist", at: who.at ?? `name:${who.name}` })}><b>{who.name}</b></a>{/each}</p>
      <p class="soft">{[a.date ?? "", a.album_type ?? "", a.label ?? "", count(a.tracks.length, "song")].filter((x) => x !== "").join(" · ")}</p>
      {#if a.saving === "looking"}<p class="soft" role="status">Saved. Looking for the songs that are missing…</p>
      {:else if a.saving === "nothing"}<p class="soft" role="status">None of its songs could be found for sure, so it isn’t saved yet. Choose them below.</p>{/if}
      {#snippet acts()}
        <button type="button" class="go" onclick={() => { notices.attempt(playListed(a.tracks)); }}><Icon name="play" fill />Play</button>
        {#if a.saving !== "looking" && !standing.guest}<button type="button" class="round" aria-label="Save {a.title}" title="Save the album" onclick={() => { notices.attempt(saveAlbum(a.at)); }}><Icon name="heart" size={24} /></button>{/if}
        <Fetch title={a.title} songs={a.tracks.flatMap((t) => (t.play.kind === "ours" ? [t.play.track.recording] : []))} missing={a.tracks.filter((t) => !onFile(t)).length} start={(format) => downloadAlbum(a.at, format)} />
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
  .wait {
    padding: 14px 28px;
  }
  .foot {
    padding: 0 28px 24px;
    font-size: var(--size-small);
  }
  p a:hover {
    text-decoration: underline;
  }
</style>
