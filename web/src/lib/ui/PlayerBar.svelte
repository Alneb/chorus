<script lang="ts">
  // Three groups (STYLE.md §6): the song; the controls over the position; where and how loud.
  import { clock, formatFrom } from "../format";
  import { player } from "../player";
  import { prefs, type Panel } from "../prefs.svelte";
  import { router } from "../router.svelte";
  import Cover from "./Cover.svelte";
  import Latin from "./Latin.svelte";
  import Glide from "./Glide.svelte";
  import Heart from "./Heart.svelte";
  import ServerGet from "./ServerGet.svelte";
  import Icon from "./Icon.svelte";
  import { openMenu, pickDevice } from "./actions";
  import { whereabouts } from "./devices";
  import { openPanel } from "./keys.svelte";
  import { albumTo, artistTo, songTo } from "./links";
  import Explicit from "./Explicit.svelte";
  import Source from "./Source.svelte";
  import To from "./To.svelte";
  import Position from "./Position.svelte";
  import StreamNotice from "./StreamNotice.svelte";
  import { swipe } from "./swipe";
  import Transport from "./Transport.svelte";
  import Volume from "./Volume.svelte";

  /** `line`: all in one line, for the wide layout. `room`: a panel can stand beside the page. */
  const { phone, line = false, room = false }: { phone: boolean; line?: boolean; room?: boolean } = $props();
  const t = $derived(player.track);
  const lines = $derived(prefs.frame === "lines" && !line);
  let song: HTMLElement | undefined = $state();
  let drag: number | undefined = $state();
  const { device: where, said } = $derived(whereabouts(player));

  const panel = (to: Panel): void => { openPanel(to, { line, room }); };
  const showing = (what: Panel): boolean => room && prefs.panel === what && (!line || prefs.beside);
</script>

{#if phone}
  <div class="mini" class:lines role="region" aria-label="Player" {@attach swipe({ ways: { up: () => { router.go({ page: "now" }); }, left: player.next, right: player.previous }, moves: () => song ?? null, share: 0.6, off: () => t === undefined })}>
    <a class="playing" href="/now" bind:this={song}>
      <span class="pic"><Cover url={t?.cover_url} name={t?.album ?? ""} size={46} /></span>
      <span><b><Glide>{t?.title ?? "Nothing playing"}</Glide></b><small class="cut" class:away={said !== undefined} aria-live="polite">{#if said !== undefined}{said}{:else}<StreamNotice>{t?.artist ?? ""}</StreamNotice>{/if}</small></span>
    </a>
    <!-- Connect from anywhere on a phone: where it plays, and moving it (owner, 2026-12-14, item 11). -->
    <button type="button" class="round" class:away={player.elsewhere} aria-haspopup="menu" aria-label="Playing on: {where}. Choose where to play" onclick={pickDevice}>
      <Icon name="device" />
    </button>
    <button type="button" class="round" aria-label={player.playing ? "Pause" : "Play"} disabled={t === undefined} onclick={player.toggle}>
      <Icon name={player.playing ? "pause" : "play"} fill size={22} />
    </button>
    <button type="button" class="round" aria-label="Next" disabled={t === undefined} onclick={player.next}>
      <Icon name="next" fill />
    </button>
    <span class="done" style:width="calc((100% - {lines ? 0 : 24}px) * {player.duration === 0 ? 0 : player.position / player.duration})"></span>
  </div>
{:else}
  {#if lines}<Position edge bind:drag />{/if}
  <div class="bar" class:lines class:line role="region" aria-label="Player">
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="playing" oncontextmenu={(e) => { if (t !== undefined) openMenu(e, { kind: "songs", tracks: [t], place: { in: "playing" } }); }}>
      <a class="pic" href="/now" aria-label="Now playing"><Cover url={t?.cover_url} name={t?.album ?? ""} size={64} /></a>
      {#if t !== undefined}
        <span class="about">
          <span class="title"><Glide><To to={songTo(t.recording)}>{t.title}<Latin text={t.title} /></To></Glide></span>
          <small class="cut"><Glide><To to={artistTo(t.artist_id)}>{t.artist}</To> · <To to={albumTo(t.album_id)}>{t.album}</To></Glide></small>
          {#if said !== undefined && !player.elsewhere}<small class="cut away" role="status">{said}</small>
          {:else}<small class="cut faint"><StreamNotice><Source streamed={t.streamed} also={t.also_streams} track={t.id} song={t.recording} /> <Explicit of={t.explicit} /> {formatFrom(t)}</StreamNotice></small>{/if}
        </span>
        <ServerGet {t} /><Heart of={{ kind: "recording", id: t.recording }} title={t.title} />
      {:else}
        <small role="status">{said ?? "Nothing playing"}</small>
      {/if}
    </div>
    <div class="middle">
      <div class="keys figures">
        {#if lines}<span>{clock(drag ?? player.position)}</span>{/if}
        <Transport />
        {#if lines}<span>{clock(player.duration)}</span>{/if}
      </div>
      {#if !lines}<Position />{/if}
    </div>
    <div class="place">
      <div>
        <button type="button" class="tool" aria-pressed={showing("lyrics")} aria-label="Lyrics" title="Lyrics" onclick={() => { panel("lyrics"); }}>
          <Icon name="lyrics" />
        </button>
        <button type="button" class="tool" aria-pressed={showing("next")} aria-label="Next songs" title="Next songs" onclick={() => { panel("next"); }}>
          <Icon name="queue" />
        </button>
        <button type="button" class="tool" class:away={player.elsewhere} aria-label="Playing on: {where}" aria-haspopup="menu" onclick={pickDevice}>
          <Icon name="device" /><span class="cut">{where}</span>
        </button>
      </div>
      <span class="volume"><Volume /></span>
    </div>
  </div>
{/if}

<style>
  .bar {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(320px, 1.7fr) minmax(0, 1fr);
    gap: 28px;
    align-items: center;
    /* The same whatever it says: a height that follows its words moved the page (owner, 2026-12-22). */
    height: 104px;
    padding: 8px 20px 8px 14px;
  }
  .playing {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .pic {
    flex: none;
    width: 64px;
    --cover-radius: 10px;
  }
  .title {
    font: var(--weight-title) 17px/1.2 var(--font-title);
    letter-spacing: -0.02em;
  }
  @media (hover: hover) {
    a:not(.playing):hover {
      text-decoration: underline;
    }
  }
  .faint {
    margin-top: 3px;
    opacity: 0.85;
  }
  .bar.lines {
    height: 88px;
  }
  /* The wide layout: the song, the controls and the position beside each other, so the page keeps its height. */
  .line {
    grid-template-columns: minmax(200px, 1fr) minmax(420px, 2.2fr) auto;
    gap: 24px;
    height: 80px;
    padding: 6px 16px;
  }
  .line .pic {
    width: 60px;
  }
  .line .middle {
    grid-template-columns: auto minmax(0, 1fr);
    align-items: center;
    gap: 14px;
  }
  .line .place {
    display: flex;
    align-items: center;
  }
  .line .volume {
    width: 120px;
  }
  .line .tool span {
    display: none;
  }
  .keys {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 14px;
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  .keys > span {
    width: 46px;
    text-align: center;
  }
  .middle {
    display: grid;
    gap: 2px;
  }
  .place {
    display: grid;
    justify-items: end;
    gap: 8px;
  }
  .place > div {
    display: flex;
    gap: 4px;
    max-width: 100%;
  }
  .tool[aria-pressed="true"],
  .away {
    color: var(--accent);
  }
  .volume {
    width: min(190px, 100%);
  }
  @media (max-width: 1100px) {
    .tool span,
    .line .volume {
      display: none;
    }
    /* A tablet or a small window: the song's name gets the room, the volume what is left. */
    .bar:not(.line) {
      grid-template-columns: minmax(0, 1.2fr) minmax(250px, 1fr) auto;
      gap: 16px;
    }
    .playing {
      gap: 10px;
    }
    .bar:not(.line) .volume {
      width: 124px;
    }
  }
  /* The times go under the controls, where beside them they left no room for the play button. */
  @media (max-width: 960px) {
    .bar.lines {
      grid-template-columns: minmax(0, 1fr) auto auto;
    }
    .keys {
      display: grid;
      grid-template-columns: 1fr 1fr;
      gap: 0;
      justify-items: center;
    }
    .keys > :global(.transport) {
      grid-row: 1;
      grid-column: 1 / 3;
      gap: 2px;
    }
  }
  .mini {
    position: relative;
    display: flex;
    align-items: center;
    height: 64px;
    touch-action: none;
    padding: 9px 6px 9px 12px;
  }
  .mini .playing {
    flex: 1;
  }
  .mini .pic {
    width: 46px;
    --cover-radius: 9px;
  }
  .mini .round {
    color: var(--ink);
  }
  .mini .away {
    color: var(--accent);
  }
  /* How far the song is: a line between the player and the places, or along its top. */
  .mini::after,
  .done {
    content: "";
    position: absolute;
    inset-inline-start: 12px;
    bottom: 0;
    height: 3px;
    border-radius: 2px;
  }
  .mini::after {
    inset-inline-end: 12px;
    background: var(--line);
  }
  .done {
    z-index: 1;
    background: var(--accent);
  }
  .mini.lines::after,
  .lines .done {
    inset-inline: 0 auto;
    top: 0;
    bottom: auto;
    border-radius: 0;
  }
  .mini.lines::after {
    inset-inline-end: 0;
  }
</style>
