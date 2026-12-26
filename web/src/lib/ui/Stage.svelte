<script lang="ts">
  // The player as the whole window (owner, 2026-12-22: "this needs to look even more inmersive"): the
  // ground takes the cover's colour, the cover and the words are as big as the window lets them, and the
  // controls go away while nobody moves the mouse. What stands beside the cover can be closed.
  import { formatFrom } from "../format";
  import { player } from "../player";
  import { prefs, type Panel } from "../prefs.svelte";
  import { openMenu, pickDevice } from "./actions";
  import Cover from "./Cover.svelte";
  import { whereabouts } from "./devices";
  import Heart from "./Heart.svelte";
  import ServerGet from "./ServerGet.svelte";
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";
  import Latin from "./Latin.svelte";
  import { albumTo, artistTo, songTo } from "./links";
  import NowPanel from "./NowPanel.svelte";
  import Position from "./Position.svelte";
  import Explicit from "./Explicit.svelte";
  import Source from "./Source.svelte";
  import StreamNotice from "./StreamNotice.svelte";
  import To from "./To.svelte";
  import Transport from "./Transport.svelte";
  import Volume from "./Volume.svelte";

  const { close }: { close: () => void } = $props();
  const t = $derived(player.track);
  const { device: where, said } = $derived(whereabouts(player));
  const VIEWS: [Panel, string, IconName][] = [["lyrics", "Lyrics", "lyrics"], ["next", "Next songs", "queue"], ["about", "About this song", "info"]];
  const beside = $derived(prefs.besideCover);

  function show(what: Panel): void {
    prefs.besideCover = !(beside && prefs.panel === what);
    prefs.panel = what;
  }

  /** The mouse has rested this long while music plays. */
  const RESTS = 3500;
  let resting = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  function wake(): void {
    resting = false;
    clearTimeout(timer);
    timer = setTimeout(() => (resting = true), RESTS);
  }
  $effect(() => {
    wake();
    return () => { clearTimeout(timer); };
  });
  const quiet = $derived(resting && player.playing && t !== undefined);

  let full = $state(document.fullscreenElement !== null);
  async function fill(): Promise<void> {
    if (document.fullscreenElement === null) await document.documentElement.requestFullscreen();
    else await document.exitFullscreen();
  }
  $effect(() => () => { if (document.fullscreenElement !== null) void document.exitFullscreen(); });

  function keys(e: KeyboardEvent): void {
    wake();
    if (e.key === "Escape" && !e.defaultPrevented && document.querySelector("[role=menu], dialog[open]") === null) close();
  }
</script>

<svelte:window onkeydown={keys} onpointermove={wake} onpointerdown={wake} />
<svelte:document onfullscreenchange={() => (full = document.fullscreenElement !== null)} />

<div class="stage" class:beside class:quiet>
  <header class="fades">
    <button type="button" class="round" aria-label="Close the player" title="Close (Esc)" onclick={close}><span class="down"><Icon name="back" size={24} /></span></button>
    <span class="views">
      {#each VIEWS as [what, name, icon] (what)}
        <button type="button" class="round" aria-pressed={beside && prefs.panel === what} aria-label={name} title={name} onclick={() => { show(what); }}><Icon name={icon} size={21} /></button>
      {/each}
      {#if document.fullscreenEnabled}<button type="button" class="round" aria-pressed={full} aria-label="Fill the screen" title="Fill the screen" onclick={() => { void fill(); }}><Icon name="full" size={21} /></button>{/if}
    </span>
  </header>
  <div class="heart">
    <section class="one" aria-label="Now playing">
      <div class="pic"><Cover url={t?.cover_url} name={t?.album ?? ""} size={1024} /></div>
      <div class="names">
        <h1>{#if t === undefined}{said ?? "Nothing playing"}{:else}<To to={songTo(t.recording)}>{t.title}</To><Latin text={t.title} line />{/if}</h1>
        {#if t !== undefined}
          <p class="artist"><To to={artistTo(t.artist_id)}>{t.artist}</To></p>
          <p class="album cut"><To to={albumTo(t.album_id)}>{t.album}</To>{#if t.year !== null && t.year !== undefined}<span class="figures year">{t.year}</span>{/if}</p>
        {/if}
      </div>
    </section>
    {#if beside}<section class="other" aria-label={VIEWS.find(([what]) => what === prefs.panel)?.[1]}><NowPanel cover={false} big tabs={false} /></section>{/if}
  </div>
  <footer class="fades">
    <Position />
    <div class="keys">
      <span class="left">
        {#if t !== undefined}
          <ServerGet {t} /><Heart of={{ kind: "recording", id: t.recording }} title={t.title} />
          <button type="button" class="round" aria-label="More about this song" aria-haspopup="menu" onclick={(e) => { openMenu(e, { kind: "songs", tracks: [t], place: { in: "playing" } }); }}><Icon name="more" /></button>
          <small class="cut"><StreamNotice><Source streamed={t.streamed} also={t.also_streams} track={t.id} song={t.recording} /> <Explicit of={t.explicit} /> {formatFrom(t)}</StreamNotice></small>
        {/if}
      </span>
      <Transport />
      <span class="right">
        <button type="button" class="tool" class:away={player.elsewhere} aria-label="Playing on: {where}" aria-haspopup="menu" onclick={pickDevice}><Icon name="device" /><span class="cut">{where}</span></button>
        <span class="volume"><Volume /></span>
      </span>
    </div>
  </footer>
</div>

<style>
  .stage {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    row-gap: 14px;
    height: 100%;
    padding: 14px clamp(20px, 3vw, 56px) 18px;
  }
  header {
    display: flex;
    justify-content: space-between;
    margin-inline: -8px;
  }
  .views {
    display: flex;
    gap: 6px;
  }
  .round[aria-pressed="true"] {
    background: color-mix(in oklab, var(--ink) 15%, transparent);
    color: var(--ink);
  }
  .down {
    display: grid;
    rotate: -90deg;
  }
  .fades {
    transition: opacity 0.35s;
  }
  .quiet {
    cursor: none;
  }
  .quiet .fades:not(:focus-within) {
    opacity: 0;
  }
  .heart {
    display: grid;
    place-items: center;
    min-height: 0;
  }
  .beside .heart {
    grid-template-columns: minmax(0, 5fr) minmax(0, 6fr);
    gap: clamp(28px, 5vw, 90px);
  }
  .one {
    display: flex;
    flex-direction: column;
    justify-content: center;
    align-items: center;
    gap: 22px;
    width: 100%;
    height: 100%;
    min-height: 0;
    container-type: inline-size;
    --cover-radius: 16px;
  }
  .beside .one {
    align-items: start;
  }
  /* As big as the window lets it: a square that gives way to the names, however many lines they take. */
  .pic {
    flex: 0 1 100cqw;
    min-height: 0;
    max-width: 100%;
    aspect-ratio: 1;
  }
  .names {
    flex: none;
    /* A long title may be wider than its cover. */
    width: max-content;
    max-width: min(86vw, 1100px);
  }
  .stage:not(.beside) .names {
    text-align: center;
  }
  .beside .names {
    max-width: 40vw;
  }
  h1 {
    display: -webkit-box;
    overflow: hidden;
    padding-bottom: 0.08em;
    font-size: clamp(30px, 3.4vw, 60px);
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }
  .artist {
    margin-top: 8px;
    font-size: clamp(18px, 1.5vw, 25px);
    font-weight: 700;
  }
  .album {
    margin-top: 2px;
    color: var(--ink-soft);
    font-size: clamp(15px, 1.15vw, 19px);
  }
  .year::before {
    content: "·";
    margin-inline: 6px;
  }
  .other {
    align-self: stretch;
    width: 100%;
    min-height: 0;
  }
  .names :global(a:hover) {
    text-decoration: underline;
  }
  footer {
    display: grid;
    gap: 4px;
  }
  .keys {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    gap: 20px;
    align-items: center;
  }
  .left,
  .right {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .right {
    justify-content: end;
    gap: 14px;
  }
  .away {
    color: var(--accent);
  }
  .volume {
    width: 170px;
  }
  @media (max-width: 1020px) {
    .volume,
    .left small {
      display: none;
    }
  }
</style>
