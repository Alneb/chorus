<script lang="ts">
  // The player as a whole page. On a desktop: the cover beside what comes next, the words or the
  // facts. On a phone: the whole screen, laid out as Spotify, YouTube Music and Finamp do for the
  // thumb (docs/REFACTOR-phone-ui.md §2): a bar to close it and the song's menu, the cover, the
  // song, the position, the controls, then where it plays (Connect), the words and the queue. Those
  // two and the facts open over it (`/now/more`, so Back closes them). Swipes: down closes, up opens
  // what comes next, and the cover goes aside to the next or the last song.
  import { flushSync } from "svelte";
  import { cubicOut } from "svelte/easing";
  import { fly } from "svelte/transition";
  import { formatFrom } from "../lib/format";
  import { player } from "../lib/player";
  import { prefs, type Panel } from "../lib/prefs.svelte";
  import { router } from "../lib/router.svelte";
  import { openMenu, pickDevice } from "../lib/ui/actions";
  import Cover from "../lib/ui/Cover.svelte";
  import { whereabouts } from "../lib/ui/devices";
  import Glide from "../lib/ui/Glide.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Latin from "../lib/ui/Latin.svelte";
  import NowPanel from "../lib/ui/NowPanel.svelte";
  import Position from "../lib/ui/Position.svelte";
  import StreamNotice from "../lib/ui/StreamNotice.svelte";
  import { swipe, type Pull } from "../lib/ui/swipe";
  import Transport from "../lib/ui/Transport.svelte";
  import { albumTo, artistTo, songTo } from "../lib/ui/links";
  import Source from "../lib/ui/Source.svelte";
  import To from "../lib/ui/To.svelte";
  const { phone }: { phone: boolean } = $props();
  const t = $derived(player.track);
  const { device: where, said } = $derived(whereabouts(player));
  let sheet: HTMLElement | undefined = $state();
  const open = $derived("more" in router.route);
  const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  /** Back where the player was opened from; home when it was opened by its address. */
  function close(): void {
    if (history.length > 1) history.back();
    else router.go({ page: "home" });
  }

  /** The words or the queue, over the player. */
  function show(panel: Panel): void {
    prefs.panel = panel;
    router.go({ page: "now", more: true });
  }

  /** The finger is drawing what comes next up over the player. */
  let drawn = $state(false);
  const SETTLES = 240;
  const settle = (to: string): void => {
    if (sheet === undefined) return;
    sheet.style.transition = still ? "none" : `translate ${String(SETTLES)}ms cubic-bezier(0.2, 0, 0, 1)`;
    sheet.style.translate = to;
  };
  const draw: Pull = {
    begin: () => {
      prefs.panel = "next";
      flushSync(() => { drawn = true; });
    },
    to: (far) => {
      if (sheet === undefined) return;
      sheet.style.transition = "none";
      sheet.style.translate = `0 max(0px, calc(100% - ${String(far)}px))`;
    },
    end: (meant) => {
      settle(meant ? "0 0" : "0 100%");
      setTimeout(() => {
        if (meant && sheet !== undefined) sheet.style.transition = sheet.style.translate = "";
        drawn = false;
      }, SETTLES);
    },
  };
</script>

{#snippet song()}
  <span class="names">
    <h1 class:cut={phone}>{#if t === undefined}{said ?? "Nothing playing"}{:else if phone}<Glide><To to={songTo(t.recording)}>{t.title}</To></Glide><Latin text={t.title} line />{:else}<To to={songTo(t.recording)}>{t.title}</To><Latin text={t.title} line />{/if}</h1>
    {#if t !== undefined}
      <p>{#if phone}<Glide><To to={artistTo(t.artist_id)} artist={t.artist}>{t.artist}</To></Glide>{:else}<To to={artistTo(t.artist_id)} artist={t.artist}>{t.artist}</To>{/if}</p>
      {#if !phone}<p class="album"><To to={albumTo(t.album_id)}>{t.album}</To>{#if t.year !== null && t.year !== undefined}<span class="figures">{t.year}</span>{/if}</p>
        <small class="made"><StreamNotice><Source streamed={t.streamed} /> {formatFrom(t)}</StreamNotice></small>{:else}<small class="cut"><StreamNotice><Source streamed={t.streamed} named /></StreamNotice></small>{/if}
    {/if}
  </span>
{/snippet}

{#if phone}
  <div class="phone" in:fly|global={{ y: "60%", opacity: 0, duration: still ? 0 : 240, easing: cubicOut }}>
    <section class="stage" aria-label="Now playing" inert={open} {@attach swipe({ ways: { down: close, up: () => { show("next"); } }, pulls: { up: draw }, leaves: ["down"] })}>
      <header class="bar">
        <button type="button" class="round" aria-label="Close the player" onclick={close}><span class="down"><Icon name="back" size={24} /></span></button>
        <span class="from">
          {#if t !== undefined}
            <small>From the album</small>
            <span><Glide><To to={albumTo(t.album_id)}>{t.album}</To></Glide></span>
          {/if}
        </span>
        <button type="button" class="round" aria-label="More about this song" aria-haspopup="menu" disabled={t === undefined}
          onclick={(e) => { if (t !== undefined) openMenu(e, { kind: "songs", tracks: [t], place: { in: "playing" } }); }}><Icon name="more" size={24} /></button>
      </header>
      <div class="pic" {@attach swipe({ ways: { left: player.next, right: player.previous }, off: () => t === undefined })}><Cover url={t?.cover_url} name={t?.album ?? ""} size={560} /></div>
      <div class="song">
        {@render song()}
        {#if t !== undefined}<Heart of={{ kind: "recording", id: t.recording }} title={t.title} />{/if}
      </div>
      <Position tall />
      <Transport big />
      <div class="tools">
        <button type="button" class="tool where" class:away={player.elsewhere} aria-haspopup="menu" aria-label="Playing on: {where}. Choose where to play" onclick={pickDevice}>
          <Icon name="device" size={20} /><span class="cut">{where}</span>
        </button>
        <button type="button" class="round" aria-label="Lyrics" onclick={() => { show("lyrics"); }}><Icon name="lyrics" /></button>
        <button type="button" class="round" aria-label="Next songs" onclick={() => { show("next"); }}><Icon name="queue" /></button>
      </div>
    </section>
    {#if open || drawn}
      <section class="sheet" aria-label="Next songs, lyrics and facts" bind:this={sheet} transition:fly={{ y: "100%", opacity: 1, duration: still || drawn ? 0 : 260, easing: cubicOut }}>
        <header {@attach swipe({ ways: { down: close }, moves: () => sheet ?? null, leaves: ["down"] })}>
          <i aria-hidden="true"></i>
          <button type="button" class="round" aria-label="Back to the player" onclick={close}><span class="down"><Icon name="back" size={22} /></span></button>
          <span class="what"><b><Glide>{t?.title ?? "Nothing playing"}</Glide></b><small class="cut">{t?.artist ?? ""}</small></span>
          <button type="button" class="round" aria-label={player.playing ? "Pause" : "Play"} disabled={t === undefined} onclick={player.toggle}><Icon name={player.playing ? "pause" : "play"} fill size={22} /></button>
        </header>
        <div class="in"><NowPanel cover={false} /></div>
      </section>
    {/if}
  </div>
{:else}
  <div class="now">
    <div class="one">
      <div class="pic"><Cover url={t?.cover_url} name={t?.album ?? ""} size={560} /></div>
      <div class="song">{@render song()}</div>
    </div>
    <div class="other"><NowPanel cover={false} big /></div>
  </div>
{/if}

<style>
  .now {
    display: grid;
    grid-template-columns: minmax(0, 5fr) minmax(0, 6fr);
    gap: 36px;
    height: 100%;
    padding: 28px;
  }
  .now .pic {
    max-width: min(100%, 56vh);
    --cover-radius: 14px;
  }
  .song {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 20px 0 8px;
  }
  h1 {
    font-size: clamp(28px, 3vw, 46px);
  }
  .names p {
    margin-top: 5px;
    color: var(--ink-soft);
    font-size: 17px;
  }
  .now .names p:not(.album) {
    margin-top: 8px;
    color: var(--ink);
    font-size: 20px;
    font-weight: 700;
  }
  .album span::before {
    content: "·";
    margin-inline: 6px;
  }
  .made {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-top: 12px;
    padding: 3px 10px;
    border-radius: 999px;
    background: var(--hover);
  }
  .other {
    min-height: 0;
  }

  .phone {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .stage {
    display: flex;
    flex-direction: column;
    gap: 10px;
    height: 100%;
    padding: 6px 20px 14px;
    /* Its swipes are ours; nothing here scrolls. */
    touch-action: none;
  }
  .bar {
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) 44px;
    align-items: center;
    gap: 8px;
  }
  .bar .round {
    color: var(--ink);
  }
  .down {
    display: grid;
    rotate: -90deg;
  }
  .from {
    display: grid;
    justify-items: center;
    text-align: center;
  }
  .from small {
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .from > span {
    max-width: 100%;
    font-weight: 700;
  }
  /* As big as the screen leaves room for: small phones keep the controls in sight. */
  .phone .pic {
    align-self: center;
    width: min(100%, calc(100dvh - 440px));
    min-width: 180px;
    margin: auto 0;
    --cover-radius: 18px;
  }
  .phone .song {
    margin: 4px 0 0;
  }
  .phone .names {
    flex: 1;
    min-width: 0;
  }
  .phone h1 {
    font-size: 26px;
    line-height: 1.15;
  }
  .phone .names p {
    margin-top: 2px;
    font-size: 16px;
  }
  .tools {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-top: 4px;
  }
  .tool {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 44px;
    padding: 0 12px 0 4px;
    border-radius: var(--radius-control);
    color: var(--ink-soft);
    font-size: 14px;
    font-weight: 600;
  }
  .away {
    color: var(--accent);
  }
  /* Over the player, whose top stays in sight behind it. */
  .sheet {
    position: absolute;
    z-index: 5;
    inset: 12px 0 0;
    display: flex;
    flex-direction: column;
    border-radius: 22px 22px 0 0;
    background: var(--panel);
    box-shadow: 0 -10px 40px rgb(0 0 0 / 0.45);
  }
  .sheet header {
    position: relative;
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) 44px;
    align-items: center;
    gap: 8px;
    flex: none;
    padding: 16px 10px 4px;
    touch-action: none;
  }
  .sheet header .round {
    color: var(--ink);
  }
  .sheet i {
    position: absolute;
    top: 8px;
    left: 50%;
    width: 36px;
    height: 4px;
    border-radius: 2px;
    background: var(--line);
    translate: -50% 0;
  }
  .what {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    text-align: center;
  }
  .in {
    flex: 1;
    min-height: 0;
  }
</style>
