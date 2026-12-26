<script lang="ts">
  // What stands in one row of a song list (SongTable), cell by cell.
  import type { Track } from "../data";
  import { clock, formatFrom } from "../format";
  import Beat from "./Beat.svelte";
  import type { Column } from "./columns";
  import Cover from "./Cover.svelte";
  import { isGap, type Gap } from "./gap";
  import Heart from "./Heart.svelte";
  import Explicit from "./Explicit.svelte";
  import Guess from "./Guess.svelte";
  import Icon from "./Icon.svelte";
  import Latin from "./Latin.svelte";
  import { albumTo, artistTo, songTo } from "./links";
  import Source from "./Source.svelte";
  import Title from "./Title.svelte";
  import To from "./To.svelte";

  interface Props {
    t: Track | Gap;
    i: number;
    /** It is the song that plays. */
    now: boolean;
    narrow: boolean;
    numbered: boolean;
    has: (c: Column) => boolean;
    play: (e: MouseEvent) => void;
    menu: (e: MouseEvent) => void;
    /** It is only the best guess: opens what else it could be. */
    doubt: ((e: MouseEvent) => void) | undefined;
  }
  const { t, i, now, narrow, numbered, has, play, menu, doubt }: Props = $props();
</script>

{#if !narrow || !has("cover")}
  <button type="button" class="no" tabindex="-1" aria-label="Play {t.title}" onclick={play}>
    {#if now}
      <span class="sign"><Beat /></span>
    {:else}
      <span class="n figures">{numbered && !isGap(t) ? (t.number ?? "–") : i + 1}</span>
    {/if}
    <span class="p"><Icon name="play" fill size={15} /></span>
  </button>
{/if}
{#if has("cover")}
  <button type="button" tabindex="-1" aria-label="Play {t.title}" onclick={play}>
    <Cover url={isGap(t) ? undefined : t.cover_url} name={t.album === "" ? t.title : t.album} size={40} />
  </button>
{/if}
{#if isGap(t)}
  <span class="names">
    <b class="title cut soft"><Title text={t.title} /></b>
    <small class="cut">{[t.busy ? "Looking for it…" : t.why, t.artist].filter((x) => x !== "").join(" · ")}</small>
  </span>
  {#if has("album")}<span class="soft cut">{t.album}</span>{/if}
  {#if has("year")}<span></span>{/if}
  {#if has("format")}<span></span>{/if}
  <span></span>
  {#if !narrow}<span class="end figures">{t.duration_ms === null ? "" : clock(t.duration_ms)}</span>{/if}
{:else}
<span class="names">
  <span class="first">
    <To to={songTo(t.recording)} cut><b class="title"><Title text={t.title} /></b></To>
    <Explicit of={t.explicit} />
    {#if !has("format")}<Source streamed={t.streamed} also={t.also_streams} track={t.id} song={t.recording} />{/if}
  </span>
  {#if has("artist") || has("cover")}
    <small class="cut">
      <To to={artistTo(t.artist_id)}>{t.artist}<Latin text={t.artist} /></To>{#if doubt !== undefined}<Guess title={t.title} open={doubt} skipped />{/if}
    </small>
  {/if}
</span>
{#if has("album")}
  <span class="soft cut"><To to={albumTo(t.album_id)}>{t.album}</To></span>
{/if}
{#if has("year")}<span class="soft end figures">{t.year ?? ""}</span>{/if}
{#if has("format")}
  <span class="soft format"><Source streamed={t.streamed} also={t.also_streams} track={t.id} song={t.recording} /><span class="cut">{formatFrom(t)}</span></span>
{/if}
<Heart of={{ kind: "recording", id: t.recording }} title={t.title} />
{#if !narrow}<span class="end figures">{clock(t.duration_ms)}</span>{/if}
{/if}
{#if isGap(t) && t.more === undefined}<span></span>{:else}
  <button type="button" class="round dots" aria-haspopup="menu" aria-label="More about {t.title}" tabindex="-1" onclick={menu}>
    <Icon name="more" />
  </button>
{/if}

<style>
  .soft {
    color: var(--ink-soft);
  }
  .format {
    display: flex;
    gap: 5px;
    align-items: center;
    min-width: 0;
  }
  .end {
    text-align: end;
  }
  .names {
    display: grid;
    min-width: 0;
  }
  .first {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .no {
    display: grid;
    place-items: center;
    height: 100%;
    color: var(--ink-soft);
  }
  .p,
  :global(.song-row:hover) .n,
  :global(.song-row:hover) .sign {
    display: none;
  }
  :global(.song-row:hover) .p {
    display: block;
    color: var(--ink);
  }
</style>
