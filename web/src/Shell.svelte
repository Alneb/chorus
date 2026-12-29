<script lang="ts">
  // The frame around every page: side bar, page, what is playing, the player bar (STYLE.md §5).
  import { onMount, tick, untrack } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import { curation } from "./lib/curation.svelte";
  import { bandcamp } from "./lib/bandcamp.svelte";
  import { downloading } from "./lib/downloading.svelte";
  import { notices } from "./lib/notices.svelte";
  import { giving } from "./lib/giving.svelte";
  import { offline } from "./lib/offline.svelte";
  import { player } from "./lib/player";
  import { prefs } from "./lib/prefs.svelte";
  import { router } from "./lib/router.svelte";
  import { adds, type Me } from "./lib/session";
  import { standing } from "./lib/standing.svelte";
  import { isUndoKey } from "./lib/undoing";
  import Icon from "./lib/ui/Icon.svelte";
  import type { IconName } from "./lib/ui/icons";
  import AppsHost from "./lib/ui/AppsHost.svelte";
  import NewsHost from "./lib/ui/NewsHost.svelte";
  import AddHost from "./lib/ui/AddHost.svelte";
  import BringHost from "./lib/ui/BringHost.svelte";
  import AskHost from "./lib/ui/AskHost.svelte";
  import { ask } from "./lib/ui/ask.svelte";
  import { whereabouts } from "./lib/ui/devices";
  import { frame, keyFor, pointed, sheet } from "./lib/ui/keys.svelte";
  import { holdPlace } from "./lib/ui/holdPlace";
  import KeySheet from "./lib/ui/KeySheet.svelte";
  import MenuHost from "./lib/ui/MenuHost.svelte";
  import CommandPalette from "./lib/ui/CommandPalette.svelte";
  import { pageName } from "./lib/ui/pageName.svelte";
  import { palette } from "./lib/ui/palette.svelte";
  import NowPanel from "./lib/ui/NowPanel.svelte";
  import Alerts from "./lib/ui/Alerts.svelte";
  import AndroidApp from "./lib/ui/AndroidApp.svelte";
  import Offline from "./lib/ui/Offline.svelte";
  import Press from "./lib/ui/Press.svelte";
  import PlayerBar from "./lib/ui/PlayerBar.svelte";
  import SideBar from "./lib/ui/SideBar.svelte";
  import TopPlaces from "./lib/ui/TopPlaces.svelte";
  import { filesDropped, filesOver } from "./lib/ui/fileDrop";
  import { DEEP } from "./lib/tint";
  import { tint } from "./lib/ui/tint.svelte";
  import Album from "./pages/Album.svelte";
  import Artist from "./pages/Artist.svelte";
  import Device from "./pages/Device.svelte";
  import Downloads from "./pages/Downloads.svelte";
  import Edit from "./pages/Edit.svelte";
  import Discogs from "./pages/Discogs.svelte";
  import Found from "./pages/Found.svelte";
  import FoundArtist from "./pages/FoundArtist.svelte";
  import Genre from "./pages/Genre.svelte";
  import Genres from "./pages/Genres.svelte";
  import Grid from "./pages/Grid.svelte";
  import History from "./pages/History.svelte";
  import Home from "./pages/Home.svelte";
  import Now from "./pages/Now.svelte";
  import Playlist from "./pages/Playlist.svelte";
  import Playlists from "./pages/Playlists.svelte";
  import Search from "./pages/Search.svelte";
  import Settings from "./pages/Settings.svelte";
  import Label from "./pages/Label.svelte";
  import Series from "./pages/Series.svelte";
  import Wanted from "./pages/Wanted.svelte";
  import Learned from "./pages/Learned.svelte";
  import Links from "./pages/Links.svelte";
  import Marks from "./pages/Marks.svelte";
  import Song from "./pages/Song.svelte";
  import Server from "./pages/Server.svelte";
  import Songs from "./pages/Songs.svelte";
  import Loved from "./pages/Loved.svelte";
  import Tidy from "./pages/Tidy.svelte";
  import Recap from "./pages/Recap.svelte";
  import Wrapped from "./pages/Wrapped.svelte";
  import Stats from "./pages/Stats.svelte";
  import TasteMap from "./pages/TasteMap.svelte";

  const { me }: { me: Me } = $props();
  const small = new MediaQuery("max-width: 720px");
  const middling = new MediaQuery("max-width: 1020px");
  const phone = $derived(small.current);
  $effect.pre(() => { standing.guest = me.standing === "guest"; standing.user = me.user; });
  const route = $derived(router.route);
  $effect(() => { if (route !== router.route) router.instead(route); });
  /** Nothing is loaded and there is nothing to say: no room is taken for it. */
  const silent = $derived(player.track === undefined && whereabouts(player).said === undefined);
  const wide = $derived(!phone && prefs.layout === "wide");
  /** The player as the whole window: nothing else is on it. */
  const whole = $derived(!phone && route.page === "now");
  const room = $derived(!phone && !middling.current && !whole && !silent);
  const pane = $derived(room && (!wide || prefs.beside));
  $effect(() => { Object.assign(frame, { line: wide, room }); });
  let view: HTMLElement | undefined = $state();

  /** Without the server there is nothing to search or discover: the device's own music leads. */
  const tabs: [string, string, IconName][] = $derived(
    offline.away
      ? [["/", "On this device", "keep"], ["/now", "Playing", "songs"], ["/settings", "Settings", "settings"]]
        : [["/", "Home", "home"], ["/search", "Search", "search"], ["/albums", "Library", "albums"], ["/history", "History", "history"]],
  );
  const libraryPages = new Set(["albums", "artists", "songs", "loved", "playlists", "album", "artist", "playlist", "folder", "genres", "genre", "composers", "composer", "label"]);
  const historyPages = new Set(["history", "stats", "map", "learned", "recap", "wrapped", "marks", "links"]);
  const tabOn = (to: string): boolean => router.path === to || (to === "/search" && route.page === "search") || (to === "/playlists" && (route.page === "playlist" || route.page === "folder")) || (to === "/albums" && libraryPages.has(route.page)) || (to === "/history" && historyPages.has(route.page));
  /** The player shows a cover, and what stands on it takes a little of its colour. */
  const cover = tint(() => player.track?.cover_url);
  const deep = tint(() => player.track?.cover_url, DEEP);
  const lines = $derived(prefs.frame === "lines");
  const playing = $derived(route.page === "now");

  onMount(() => {
    curation.allowed = me.curate;
    curation.adds = adds(me);
    downloading.read();
    // Whether the side bar has a place for it; nothing else waits for that.
    if (!offline.away) void bandcamp.load().catch(() => undefined);
    notices.attempt(Promise.all([player.start(), me.admin && !offline.away ? giving.load() : undefined]));
  });

  // The player's song can come to the server while it plays: it says so then, not at the next song.
  let read: { of: string; came: ReadonlySet<string> } | undefined;
  $effect(() => {
    const [on, came] = [player.track, downloading.came];
    if (typeof on?.streamed === "string" && came.has(on.recording) && (read?.of !== on.recording || read.came !== came)) {
      read = { of: on.recording, came };
      untrack(() => void player.facts().catch(() => undefined));
    }
  });

  // A new page starts at its top; Back returns to where it was left.
  $effect(() => {
    void router.path;
    const top = router.top;
    let left = false;
    let stop: (() => void) | undefined;
    void tick().then(() => {
      if (!left && view !== undefined) stop = holdPlace(view, top, router.placing);
    });
    return () => {
      left = true;
      stop?.();
    };
  });

  function keys(e: KeyboardEvent): void {
    const on = e.target instanceof HTMLElement ? e.target : undefined;
    const typing = on?.matches("input:not([type=range], [type=radio], [type=checkbox]), textarea, select") === true;
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      palette.open = !palette.open;
      return;
    }
    if (isUndoKey(e, typing)) {
      if (notices.undo()) e.preventDefault();
      return;
    }
    if (palette.open || sheet.open || ask.question !== undefined || e.defaultPrevented) return;
    if (e.key === "Escape" && typing) on.blur();
    if (typing || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "/") {
      e.preventDefault();
      if (route.page !== "search") router.go({ page: "search" });
      void tick().then(() => document.querySelector<HTMLElement>("[data-search]")?.focus());
      return;
    }
    const key = keyFor(e, on);
    if (key === undefined || e.repeat && key.on.includes(" ")) return;
    e.preventDefault();
    key.act();
  }
</script>

<svelte:window onkeydown={keys} onpointerdowncapture={pointed} onclick={router.follow} ondragover={filesOver} ondrop={filesDropped} />
<svelte:head>
  <title>{player.playing && player.track !== undefined ? `${player.track.title} · ${player.track.artist}` : pageName.text === "" ? "chorus" : `${pageName.text} · chorus`}</title>
</svelte:head>

<div class="shell" class:phone class:pane class:lines class:wide class:whole class:tinted={phone && playing} {@attach phone && playing && deep}>
  {#if wide && !whole}<div class="top ground tinted" {@attach !lines && cover}><TopPlaces {me} /></div>
  {:else if !phone && !whole}<aside class="left ground"><SideBar {me} /></aside>{/if}
  <main class="view" class:playing={phone && playing} class:ground={whole} class:tinted={whole} {@attach whole && deep} data-view bind:this={view}>
    <Offline />
    <AndroidApp />
    <Alerts manage={me.manage === true} />
    {#if route.page === "device" || (route.page === "home" && offline.away)}<Device />
    {:else if route.page === "home"}<Home {me} />
    {:else if route.page === "search"}<Search />
    {:else if route.page === "albums" || route.page === "artists"}{#key route.page}<Grid kind={route.page} />{/key}
    {:else if route.page === "songs"}<Songs />
    {:else if route.page === "loved"}<Loved />
    {:else if route.page === "wanted"}<Wanted />
    {:else if route.page === "playlists"}<Playlists />
    {:else if route.page === "folder"}{#key route.id}<Playlists at={route.id} />{/key}
    {:else if route.page === "history"}<History />
    {:else if route.page === "settings"}<Settings user={me.user} admin={me.admin} tab={"tab" in route ? route.tab : "look"} />
    {:else if route.page === "now"}<Now {phone} />
    {:else if route.page === "album"}{#key route.id}<Album id={route.id} />{/key}
    {:else if route.page === "artist"}{#key route.id}<Artist id={route.id} />{/key}
    {:else if route.page === "found"}{#key route.at}{#if route.what === "album"}<Found at={route.at} />{:else}<FoundArtist at={route.at} />{/if}{/key}
    {:else if route.page === "discogs"}{#key route.at}<Discogs at={route.at} />{/key}
    {:else if route.page === "song"}{#key route.id}<Song id={route.id} />{/key}
    {:else if route.page === "marks"}<Marks />
    {:else if route.page === "links"}<Links />
    {:else if route.page === "stats"}<Stats />
    {:else if route.page === "map"}<TasteMap />
    {:else if route.page === "learned"}<Learned />
    {:else if route.page === "recap"}<Recap />
    {:else if route.page === "wrapped"}<Wrapped />
    {:else if route.page === "server" && me.manage}<Server user={me.user} tab={"tab" in route ? route.tab : "library"} />
    {:else if route.page === "edit" && me.curate}{#key route.of.id}<Edit of={route.of} />{/key}
    {:else if route.page === "tidy" && me.curate}<Tidy admin={me.admin} tab={"tab" in route ? route.tab : "todo"} />
    {:else if route.page === "downloads" && adds(me)}<Downloads />
    {:else if route.page === "genres" || route.page === "composers"}{#key route.page}<Genres what={route.page} />{/key}
    {:else if route.page === "genre" || route.page === "composer"}{#key route.id}<Genre of={route} />{/key}
    {:else if route.page === "label"}{#key route.name}<Label name={route.name} />{/key}
    {:else if route.page === "series"}{#key route.id}<Series id={route.id} />{/key}
    {:else if route.page === "playlist"}{#key route.id}<Playlist id={route.id} />{/key}
    {:else}<p class="lost">There is nothing at this address. <a href="/">Go home</a></p>{/if}
  </main>
  {#if pane}<aside class="right ground" aria-label="Now playing"><NowPanel cover={false} /></aside>{/if}
  {#if !phone}{#if !whole}<div class="player ground tinted" {@attach cover}><PlayerBar {phone} line={wide} {room} /></div>{/if}
  {:else if !playing}
    <!-- One ground for the player and the places in Sheet; in Lines only the player takes the cover's colour. -->
    <div class="foot ground tinted" {@attach !silent && !lines && cover}>
      {#if !silent}<div class="ground tinted" class:strip={lines} {@attach lines && cover}><PlayerBar {phone} /></div>{/if}
      <nav class="places" aria-label="Places">
        {#each tabs as [to, label, icon] (to)}
          <a href={to} aria-current={tabOn(to) ? "page" : undefined}><Icon name={icon} size={23} />{label}</a>
        {/each}
      </nav>
    </div>
  {/if}
</div>
<!-- A page changes without a load, so a screen reader is told which one it is. -->
<p class="spoken" aria-live="polite">{pageName.text}</p>
<MenuHost />
<CommandPalette />
<KeySheet />
<AskHost />
<AddHost />
<BringHost />
<AppsHost />
<NewsHost adds={adds(me)} />
<Press />
<div class="notice" role="status">{#if notices.text !== ""}<p onpointerenter={notices.stay} onpointerleave={notices.go} onfocusin={notices.stay} onfocusout={notices.go}>{notices.text}{#if notices.offer !== undefined}<button type="button" onclick={notices.accept}>{notices.offer.label}</button>{/if}</p>{/if}</div>

<style>
  .shell {
    display: grid;
    grid-template: "left view" minmax(0, 1fr) "player player" auto / 236px minmax(0, 1fr);
    height: 100dvh;
    /* What a corner of the page uncovers lies under everything (`.foot::before`). */
    isolation: isolate;
    /* A double click plays; it must not mark the page. Words stay copyable (Lyrics). */
    user-select: none;
  }
  .pane {
    grid-template: "left view right" minmax(0, 1fr) "player player player" auto / 236px minmax(0, 1fr) clamp(260px, 22vw, 340px);
  }
  .wide {
    grid-template: "player" auto "top" auto "view" minmax(0, 1fr) / minmax(0, 1fr);
  }
  .wide.pane {
    grid-template: "player player" auto "top top" auto "view right" minmax(0, 1fr) / minmax(0, 1fr) clamp(280px, 24vw, 380px);
  }
  .whole,
  .whole.pane {
    grid-template: "view" minmax(0, 1fr) / minmax(0, 1fr);
  }
  .top {
    grid-area: top;
    background: var(--panel);
  }
  .left {
    grid-area: left;
    overflow: auto;
    scrollbar-width: none;
  }
  .view {
    grid-area: view;
    position: relative;
    margin: var(--gap-page) var(--gap-page) var(--gap-page) 0;
    border-radius: var(--radius-page);
    background: var(--panel);
    overflow: auto;
    /* Vertical only: on the x axis it would turn off Firefox's swipe back and forward. */
    overscroll-behavior-y: contain;
    scrollbar-width: thin;
    scrollbar-color: var(--line) transparent;
  }
  .right {
    grid-area: right;
    overflow: hidden;
  }
  .pane .view {
    margin-inline-end: 0;
  }
  .wide .view {
    margin: 0 var(--gap-page) var(--gap-page);
  }
  .whole .view {
    margin: 0;
    border-radius: 0;
  }
  .player {
    grid-area: player;
    background: var(--panel);
  }
  /* Lines: nothing floats; a thin line parts one from the next. */
  .lines .view {
    margin: 0;
    border-radius: 0;
  }
  .lines .left {
    border-inline-end: 1px solid var(--line);
  }
  .lines .top {
    border-block: 1px solid var(--line);
  }
  .lines .right {
    border-inline-start: 1px solid var(--line);
  }
  .phone {
    grid-template: "view" minmax(0, 1fr) "foot" auto / minmax(0, 1fr);
    padding: var(--safe-top) var(--safe-right) 0 var(--safe-left);
    background: var(--panel);
  }
  .phone .view {
    margin: 0;
    border-radius: 0 0 var(--radius-page) var(--radius-page);
  }
  .phone .playing,
  .phone.lines .view {
    border-radius: 0;
  }
  .phone .playing {
    padding-bottom: var(--safe-bottom);
  }
  .foot {
    position: relative;
    grid-area: foot;
    margin: 0 calc(-1 * var(--safe-right)) 0 calc(-1 * var(--safe-left));
    padding: 0 var(--safe-right) var(--safe-bottom) var(--safe-left);
    background: var(--panel);
  }
  .foot::before {
    content: "";
    position: absolute;
    z-index: -1;
    inset: calc(-1 * var(--radius-page)) 0 100%;
    background: inherit;
  }
  /* The one inside takes what the foot has, unless it is painted itself. */
  .foot > .ground:not(.strip) {
    --panel: inherit;
  }
  .strip {
    background: var(--panel);
  }
  .places {
    display: flex;
    justify-content: space-around;
    padding: 4px 12px 8px;
  }
  .places a {
    display: grid;
    flex: 1;
    justify-items: center;
    align-content: center;
    gap: 3px;
    min-height: 52px;
    color: var(--ink-soft);
    font-size: 12.5px;
    font-weight: 550;
  }
  .places a:active {
    color: var(--ink);
  }
  .places [aria-current] {
    color: var(--ink);
    font-weight: 750;
  }
  .places [aria-current] :global(svg) {
    stroke-width: 2.5;
  }
  .phone .view {
    view-transition-name: page;
  }
  /* The player has the screen, less the line that says there is no connection. */
  .playing {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .lost {
    padding: 28px var(--side);
  }
  .lost a {
    text-decoration: underline;
  }
  .spoken {
    position: absolute;
    overflow: hidden;
    width: 1px;
    height: 1px;
    clip-path: inset(50%);
  }
  .notice p {
    user-select: text;
    position: fixed;
    z-index: 30;
    inset-inline: 0;
    bottom: calc(140px + var(--safe-bottom));
    width: fit-content;
    margin-inline: auto;
    max-width: min(90vw, 520px);
    padding: 11px 18px;
    border-radius: 22px;
    background: var(--ink);
    color: var(--panel);
    font-weight: 600;
  }
  .notice button {
    margin-inline-start: 16px;
    font-weight: 700;
    text-decoration: underline;
  }
</style>
