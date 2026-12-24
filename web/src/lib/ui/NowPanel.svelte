<script lang="ts">
  // The right pane: the song's cover, then what follows, its words or its facts.
  import { recording } from "../data";
  import { clock, formatFrom } from "../format";
  import { player } from "../player";
  import { prefs, type Panel } from "../prefs.svelte";
  import { href } from "../router.svelte";
  import { standing } from "../standing.svelte";
  import Cover from "./Cover.svelte";
  import Load from "./Load.svelte";
  import { albumTo, artistTo } from "./links";
  import SongNames from "./SongNames.svelte";
  import Source from "./Source.svelte";
  import Stars from "./Stars.svelte";
  import Lyrics from "./Lyrics.svelte";
  import To from "./To.svelte";
  import UpNext from "./UpNext.svelte";

  /** `tabs`: its own; the whole-window player has them among its buttons. */
  const { cover = true, big = false, tabs = true }: { cover?: boolean; big?: boolean; tabs?: boolean } = $props();
  const t = $derived(player.track);
  const TABS: [Panel, string][] = [["next", "Next"], ["lyrics", "Lyrics"], ["about", "About"]];
</script>

<div class="now">
  {#if cover}
    <a href="/now" aria-label="Now playing"><Cover url={t?.cover_url} name={t?.album ?? ""} size={300} /></a>
    <div class="song">
      {#if t === undefined}<p class="title">Nothing playing</p>{:else}<span class="title"><SongNames {t} /></span>{/if}
    </div>
  {/if}
  {#if tabs}<div class="tabs" role="tablist">
    {#each TABS as [id, label] (id)}
      <button type="button" role="tab" aria-selected={prefs.panel === id} onclick={() => (prefs.panel = id)}>{label}</button>
    {/each}
  </div>{/if}
  <div class="content" role={tabs ? "tabpanel" : undefined} data-view>
    {#if prefs.panel === "next"}
      <UpNext titled={!tabs} />
    {:else if t === undefined}
      <p><small>Play something first.</small></p>
    {:else if prefs.panel === "lyrics"}
      <Lyrics track={t} {big} />
    {:else}
      <!-- A guest has no page of the song: what the player knows of it is what there is. -->
      <Load load={async () => (standing.guest ? undefined : recording(t.recording))}>
        {#snippet children(r)}
          <dl>
            {#if r !== undefined}<dt class="rating">Rating</dt><dd><Stars of={{ kind: "recording", id: t.recording }} title={t.title} /></dd>{/if}
            <dt>Album</dt><dd><To to={albumTo(t.album_id)}>{t.album}</To></dd>
            {#if t.year !== null && t.year !== undefined}<dt>Year</dt><dd>{t.year}</dd>{/if}
            <dt>Plays from</dt><dd><Source streamed={t.streamed} also={t.also_streams} track={t.id} /> {formatFrom(t)}</dd>
            <dt>Length</dt><dd>{clock(t.duration_ms)}</dd>
            {#if r === undefined}
              <dt>Artist</dt><dd><To to={artistTo(t.artist_id)} artist={t.artist}>{t.artist}</To></dd>
            {:else if r.credit.length > 0}
              <dt>Artists</dt>
              <dd>{#each r.credit as c (c.artist)}<a href={href({ page: "artist", id: c.artist })}>{c.credited_as}</a>{c.join}{/each}</dd>
            {/if}
            {#if t.loudness !== null && t.loudness !== undefined}
              <dt>Loudness</dt><dd>{(t.loudness.track.lufs_x100 / 100).toFixed(1)} LUFS</dd>
            {/if}
            {#if r !== undefined && r.appearances.length > 1}<dt>Also on</dt>
              <dd>{#each r.appearances.filter((a) => a.edition !== t.album_id) as a (a.track)}<a class="cut" href={href({ page: "album", id: a.edition })}>{a.edition_title}</a>{/each}</dd>
            {/if}
            {#if r?.isrc !== null && r?.isrc !== undefined}<dt>ISRC</dt><dd class="figures">{r.isrc}</dd>{/if}
          </dl>
          {#if r !== undefined}<p><a class="more" href={href({ page: "song", id: t.recording })}>All about this song</a></p>{/if}
        {/snippet}
      </Load>
    {/if}
  </div>
</div>

<style>
  .now {
    display: flex;
    flex-direction: column;
    height: 100%;
    padding: 16px 16px 0;
  }
  .song {
    margin: 14px 0 12px;
  }
  .title {
    font: var(--weight-title) 23px/1.2 var(--font-title);
    letter-spacing: -0.03em;
  }
  .tabs {
    display: flex;
    flex: none;
    gap: 4px;
    margin-inline: -8px;
  }
  .tabs button {
    height: 36px;
    padding: 0 8px;
    border-radius: var(--radius-control);
    color: var(--ink-soft);
    font-size: 16px;
    font-weight: 550;
  }
  .tabs button:hover {
    background: var(--hover);
  }
  .tabs [aria-selected="true"] {
    color: var(--ink);
    font-weight: 750;
  }
  @media (pointer: coarse) {
    .tabs button {
      height: 44px;
    }
  }
  .content {
    flex: 1;
    min-height: 0;
    overflow: auto;
    margin: 0 -8px;
    padding: 12px 8px 16px;
    scrollbar-width: none;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 9px 16px;
    align-items: baseline;
  }
  .rating {
    align-self: center;
  }
  .more {
    display: inline-block;
    margin-top: 16px;
    font-weight: 600;
    text-decoration: underline;
  }
  a:hover {
    text-decoration: underline;
  }
</style>
