<script lang="ts">
  // The player as a whole page. On a desktop: the cover beside what comes next, the words or the
  // facts. On a phone: the whole screen, laid out as Spotify, YouTube Music and Finamp do for the
  // thumb (docs/REFACTOR-phone-ui.md §2): a bar to close it and the song's menu, the cover, the
  // song, the position, the controls, then where it plays (Connect), the words and the queue; what
  // comes next, the words and the facts follow below it.
  import { formatFrom } from "../lib/format";
  import { player } from "../lib/player";
  import { prefs, type Panel } from "../lib/prefs.svelte";
  import { router } from "../lib/router.svelte";
  import { openMenu, pickDevice } from "../lib/ui/actions";
  import Cover from "../lib/ui/Cover.svelte";
  import { whereabouts } from "../lib/ui/devices";
  import Heart from "../lib/ui/Heart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Latin from "../lib/ui/Latin.svelte";
  import NowPanel from "../lib/ui/NowPanel.svelte";
  import Position from "../lib/ui/Position.svelte";
  import StreamNotice from "../lib/ui/StreamNotice.svelte";
  import Transport from "../lib/ui/Transport.svelte";
  import { albumTo, artistTo, songTo } from "../lib/ui/links";
  import Source from "../lib/ui/Source.svelte";
  import To from "../lib/ui/To.svelte";
  const { phone }: { phone: boolean } = $props();
  const t = $derived(player.track);
  const { device: where, said } = $derived(whereabouts(player));
  let below: HTMLElement | undefined = $state();

  /** Back where the player was opened from; home when it was opened by its address. */
  function close(): void {
    if (history.length > 1) history.back();
    else router.go({ page: "home" });
  }

  /** The words or the queue, below the controls. */
  function show(panel: Panel): void {
    prefs.panel = panel;
    below?.scrollIntoView({ behavior: "smooth", block: "start" });
  }
</script>

{#snippet song()}
  <span class="names">
    <h1 class:cut={phone}>{#if t === undefined}{said ?? "Nothing playing"}{:else}<To to={songTo(t.recording)}>{t.title}</To><Latin text={t.title} line />{/if}</h1>
    {#if t !== undefined}
      <p class:cut={phone}><To to={artistTo(t.artist_id)}>{t.artist}</To>{#if !phone}
        · <To to={albumTo(t.album_id)}>{t.album}</To>{/if}</p>
      {#if !phone}<small><Source streamed={t.streamed} /> {formatFrom(t)}</small>{:else}<small><Source streamed={t.streamed} named /></small>{/if}
    {/if}
  </span>
{/snippet}

{#if phone}
  <div class="phone">
    <section class="stage" aria-label="Now playing">
      <header class="bar">
        <button type="button" class="round" aria-label="Close the player" onclick={close}><span class="down"><Icon name="back" size={24} /></span></button>
        <span class="from">
          {#if t !== undefined}
            <small>From the album</small>
            <span class="cut"><To to={albumTo(t.album_id)}>{t.album}</To></span>
          {/if}
        </span>
        <button type="button" class="round" aria-label="More about this song" aria-haspopup="menu" disabled={t === undefined}
          onclick={(e) => { if (t !== undefined) openMenu(e, { kind: "songs", tracks: [t], place: { in: "playing" } }); }}><Icon name="more" size={24} /></button>
      </header>
      <div class="pic"><Cover url={t?.cover_url} name={t?.album ?? ""} size={560} /></div>
      <div class="song">
        {@render song()}
        {#if t !== undefined}<Heart of={{ kind: "recording", id: t.recording }} title={t.title} />{/if}
      </div>
      <Position tall />
      <Transport big />
      <StreamNotice />
      <div class="tools">
        <button type="button" class="tool where" class:away={player.elsewhere} aria-haspopup="menu" aria-label="Playing on: {where}. Choose where to play" onclick={pickDevice}>
          <Icon name="device" size={20} /><span class="cut">{where}</span>
        </button>
        <button type="button" class="round" aria-label="Lyrics" aria-pressed={prefs.panel === "lyrics"} onclick={() => { show("lyrics"); }}><Icon name="lyrics" /></button>
        <button type="button" class="round" aria-label="Next songs" aria-pressed={prefs.panel === "next"} onclick={() => { show("next"); }}><Icon name="queue" /></button>
      </div>
    </section>
    <div class="below" bind:this={below}><NowPanel cover={false} /></div>
  </div>
{:else}
  <div class="now">
    <div class="one">
      <div class="pic"><Cover url={t?.cover_url} name={t?.album ?? ""} size={560} /></div>
      <div class="song">{@render song()}</div>
    <StreamNotice />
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
  .other {
    min-height: 0;
  }

  /* The phone: the first screen is the player, the queue and the words are below it. */
  .stage {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-height: calc(100dvh - var(--safe-top) - var(--safe-bottom));
    padding: 6px 20px 14px;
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
  .tools .round[aria-pressed="true"] {
    color: var(--accent);
  }
  .below {
    height: calc(100dvh - var(--safe-top) - var(--safe-bottom));
    scroll-margin-top: 0;
  }
</style>
