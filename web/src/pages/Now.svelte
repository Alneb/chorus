<script lang="ts">
  // The player as a whole page. On a desktop it is the whole window (Stage.svelte). On a phone: the whole screen, laid out as Spotify, YouTube Music and Finamp do for the
  // thumb: a bar to close it and the song's menu, the cover, the
  // song, the position, the controls, then where it plays (Connect), the words and the queue. Those
  // two and the facts open over it (`/now/more`, so Back closes them). Swipes: down closes, up opens
  // what comes next, and the cover goes aside to the next or the last song.
  import { flushSync, untrack } from "svelte";
  import { cubicOut } from "svelte/easing";
  import { fly } from "svelte/transition";
  import { player } from "../lib/player";
  import { prefs, type Panel } from "../lib/prefs.svelte";
  import { radio } from "../lib/radio.svelte";
  import { router } from "../lib/router.svelte";
  import { openMenu, pickDevice } from "../lib/ui/actions";
  import Cover from "../lib/ui/Cover.svelte";
  import { whereabouts } from "../lib/ui/devices";
  import { followRadio } from "../lib/ui/followRadio.svelte";
  import Glide from "../lib/ui/Glide.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import ServerGet from "../lib/ui/ServerGet.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Latin from "../lib/ui/Latin.svelte";
  import NowPanel from "../lib/ui/NowPanel.svelte";
  import Position from "../lib/ui/Position.svelte";
  import StreamNotice from "../lib/ui/StreamNotice.svelte";
  import { swipe, type Pull } from "../lib/ui/swipe";
  import Transport from "../lib/ui/Transport.svelte";
  import { artistTo, songTo } from "../lib/ui/links";
  import { originOf, type Origin } from "../lib/ui/origin";
  import { named } from "../lib/ui/originNamed";
  import Stage from "../lib/ui/Stage.svelte";
  import Source from "../lib/ui/Source.svelte";
  import To from "../lib/ui/To.svelte";
  const { phone }: { phone: boolean } = $props();
  const t = $derived(player.track);
  const { device: where, said } = $derived(whereabouts(player));
  let sheet: HTMLElement | undefined = $state();
  const open = $derived("more" in router.route);
  const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  followRadio();
  /** The playlist or artist that plays, once its name is here. */
  let origin: Origin | undefined = $state.raw();
  const from = $derived(radio.now === undefined ? player.source : undefined);
  const key = $derived(JSON.stringify(from));
  $effect(() => {
    const asked = key;
    origin = undefined;
    // Without its name (offline, or gone) the album is said instead.
    named(untrack(() => from)).then((o) => { if (asked === key) origin = o; }, () => undefined);
  });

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

{#if phone}
  <div class="phone" in:fly|global={{ y: "60%", opacity: 0, duration: still ? 0 : 240, easing: cubicOut }}>
    <section class="stage" aria-label="Now playing" inert={open} {@attach swipe({ ways: { down: close, up: () => { show("next"); } }, pulls: { up: draw }, leaves: ["down"] })}>
      <header class="bar">
        <button type="button" class="round" aria-label="Close the player" onclick={close}><span class="down"><Icon name="back" size={24} /></span></button>
        <span class="from">
          {#if t !== undefined}
            {@const from = origin ?? originOf(player.source, t, radio.now?.of.name)}
            <small>{from.line}</small>
            <span>{#key from.name}<Glide><To to={from.to}>{from.name}</To></Glide>{/key}</span>
          {/if}
        </span>
        <button type="button" class="round" aria-label="More about this song" aria-haspopup="menu" disabled={t === undefined}
          onclick={(e) => { if (t !== undefined) openMenu(e, { kind: "songs", tracks: [t], place: { in: "playing" } }); }}><Icon name="more" size={24} /></button>
      </header>
      <div class="pic" {@attach swipe({ ways: { left: player.next, right: player.previous }, off: () => t === undefined })}><Cover url={t?.cover_url} name={t?.album ?? ""} size={560} /></div>
      <div class="song">
        <span class="names">
          <h1 class="cut">{#if t === undefined}{said ?? "Nothing playing"}{:else}<Glide><To to={songTo(t.recording)}>{t.title}</To></Glide><Latin text={t.title} line />{/if}</h1>
          {#if t !== undefined}
            <p><Glide><To to={artistTo(t.artist_id)}>{t.artist}</To></Glide></p>
            <small class="cut"><StreamNotice><Source streamed={t.streamed} also={t.also_streams} track={t.id} named /></StreamNotice></small>
          {/if}
        </span>
        {#if t !== undefined}<ServerGet {t} /><Heart of={{ kind: "recording", id: t.recording }} title={t.title} />{/if}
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
  <Stage {close} />
{/if}

<style>
  .song {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 4px 0 0;
  }
  .names p {
    margin-top: 2px;
    color: var(--ink-soft);
    font-size: 16px;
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
  .phone .names {
    flex: 1;
    min-width: 0;
  }
  .phone h1 {
    font-size: 26px;
    line-height: 1.15;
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
