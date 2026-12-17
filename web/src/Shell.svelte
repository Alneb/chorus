<script lang="ts">
  // The frame around every page: side bar, page, what is playing, the player bar (STYLE.md §5).
  import { onMount, tick } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import { curation } from "./lib/curation.svelte";
  import { forGuest } from "./lib/guest";
  import { marks } from "./lib/marks.svelte";
  import { notices } from "./lib/notices.svelte";
  import { offline } from "./lib/offline.svelte";
  import { player } from "./lib/player";
  import { prefs } from "./lib/prefs.svelte";
  import { router } from "./lib/router.svelte";
  import type { Me } from "./lib/session";
  import { standing } from "./lib/standing.svelte";
  import Icon from "./lib/ui/Icon.svelte";
  import type { IconName } from "./lib/ui/icons";
  import AskHost from "./lib/ui/AskHost.svelte";
  import { ask } from "./lib/ui/ask.svelte";
  import { whereabouts } from "./lib/ui/devices";
  import MenuHost from "./lib/ui/MenuHost.svelte";
  import CommandPalette from "./lib/ui/CommandPalette.svelte";
  import { palette } from "./lib/ui/palette.svelte";
  import NowPanel from "./lib/ui/NowPanel.svelte";
  import Offline from "./lib/ui/Offline.svelte";
  import PlayerBar from "./lib/ui/PlayerBar.svelte";
  import SideBar from "./lib/ui/SideBar.svelte";
  import Album from "./pages/Album.svelte";
  import Artist from "./pages/Artist.svelte";
  import Device from "./pages/Device.svelte";
  import Downloads from "./pages/Downloads.svelte";
  import Edit from "./pages/Edit.svelte";
  import Found from "./pages/Found.svelte";
  import FoundArtist from "./pages/FoundArtist.svelte";
  import Discover from "./pages/Discover.svelte";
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
  import Links from "./pages/Links.svelte";
  import Marks from "./pages/Marks.svelte";
  import Song from "./pages/Song.svelte";
  import Server from "./pages/Server.svelte";
  import Songs from "./pages/Songs.svelte";
  import Loved from "./pages/Loved.svelte";
  import Tidy from "./pages/Tidy.svelte";
  import Stats from "./pages/Stats.svelte";

  const { me }: { me: Me } = $props();
  const small = new MediaQuery("max-width: 720px");
  const middling = new MediaQuery("max-width: 1020px");
  const phone = $derived(small.current);
  // Before any page is made: a guest's pages ask for nothing of the library (guest.ts).
  $effect.pre(() => { standing.guest = me.standing === "guest"; });
  const route = $derived(me.standing === "guest" ? forGuest(router.route, offline.away) : router.route);
  $effect(() => { if (route !== router.route && router.route.page !== "home") router.instead(route); });
  /** Nothing is loaded and there is nothing to say: no room is taken for it. */
  const silent = $derived(player.track === undefined && whereabouts(player).said === undefined);
  const pane = $derived(!phone && !middling.current && prefs.layout === "panes" && route.page !== "now" && !silent);
  let view: HTMLElement | undefined = $state();

  /** Without the server there is nothing to search or discover: the device's own music leads. */
  const tabs: [string, string, IconName][] = $derived(
    offline.away
      ? [["/", "On this device", "keep"], ["/now", "Playing", "songs"], ["/settings", "Settings", "settings"]]
      : me.standing === "guest"
        ? [["/search", "Search", "search"], ["/playlists", "Playlists", "list"], ["/loved", "Loved", "heart"], ["/history", "History", "history"], ["/settings", "Settings", "settings"]]
        : [["/", "Home", "home"], ["/search", "Search", "search"], ["/discover", "Discover", "discover"], ["/albums", "Library", "albums"]],
  );
  const libraryPages = new Set(["albums", "artists", "songs", "loved", "playlists", "album", "artist", "playlist", "folder"]);
  const tabOn = (to: string): boolean => router.path === to || (to === "/search" && route.page === "search") || (to === "/playlists" && (route.page === "playlist" || route.page === "folder")) || (to === "/albums" && libraryPages.has(route.page));

  onMount(() => {
    curation.allowed = me.curate;
    notices.attempt(Promise.all([player.start(), marks.load()]));
  });

  // A new page starts at its top; Back returns to where it was left, once its data is there.
  $effect(() => {
    void router.path;
    const top = router.top;
    let tries = 0;
    let asked: number | undefined;
    const place = (): void => {
      if (view === undefined) return;
      view.scrollTop = top;
      if (view.scrollTop < top - 1 && tries++ < 40) asked = requestAnimationFrame(place);
    };
    void tick().then(place);
    return () => {
      if (asked !== undefined) cancelAnimationFrame(asked);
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
    if (palette.open || ask.question !== undefined) return;
    if (e.key === "Escape" && typing) on.blur();
    if (typing || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "/") {
      e.preventDefault();
      if (route.page !== "search" && route.page !== "discover") router.go({ page: "search" });
      void tick().then(() => document.querySelector<HTMLElement>("[data-search]")?.focus());
    } else if (e.key === " " && on?.closest("button, a, input, [role=menu]") === null) {
      e.preventDefault();
      player.toggle();
    } else if (e.key === "n") player.next();
    else if (e.key === "p") player.previous();
  }
</script>

<svelte:window onkeydown={keys} onclick={router.follow} />
<svelte:head>
  <title>{player.playing && player.track !== undefined ? `${player.track.title} · ${player.track.artist}` : "chorus"}</title>
</svelte:head>

<div class="shell" class:phone class:pane class:wide={!phone && prefs.layout === "wide"}>
  {#if !phone}<aside class="left panel"><SideBar {me} /></aside>{/if}
  <main class="view" class:panel={!phone} class:playing={phone && route.page === "now"} data-view bind:this={view}>
    <Offline />
    {#if route.page === "device" || (route.page === "home" && offline.away)}<Device />
    {:else if route.page === "home"}<Home {me} />
    {:else if route.page === "search"}<Search />
    {:else if route.page === "discover"}<Discover />
    {:else if route.page === "albums" || route.page === "artists"}{#key route.page}<Grid kind={route.page} />{/key}
    {:else if route.page === "songs"}<Songs />
    {:else if route.page === "loved"}<Loved />
    {:else if route.page === "playlists"}<Playlists />
    {:else if route.page === "folder"}{#key route.id}<Playlists at={route.id} />{/key}
    {:else if route.page === "history"}<History />
    {:else if route.page === "settings"}<Settings user={me.user} admin={me.admin} tab={"tab" in route ? route.tab : "look"} />
    {:else if route.page === "now"}<Now {phone} />
    {:else if route.page === "album"}{#key route.id}<Album id={route.id} />{/key}
    {:else if route.page === "artist"}{#key route.id}<Artist id={route.id} />{/key}
    {:else if route.page === "found"}{#key route.at}{#if route.what === "album"}<Found at={route.at} />{:else}<FoundArtist at={route.at} />{/if}{/key}
    {:else if route.page === "song"}{#key route.id}<Song id={route.id} />{/key}
    {:else if route.page === "marks"}<Marks />
    {:else if route.page === "links"}<Links />
    {:else if route.page === "stats"}<Stats />
    {:else if route.page === "server" && me.manage}<Server user={me.user} tab={"tab" in route ? route.tab : "library"} />
    {:else if route.page === "edit" && me.curate}{#key route.of.id}<Edit of={route.of} />{/key}
    {:else if route.page === "tidy" && me.curate}<Tidy tab={"tab" in route ? route.tab : "todo"} />
    {:else if route.page === "downloads" && me.curate}<Downloads />
    {:else if route.page === "genres" || route.page === "composers"}{#key route.page}<Genres what={route.page} />{/key}
    {:else if route.page === "genre" || route.page === "composer"}{#key route.id}<Genre of={route} />{/key}
    {:else if route.page === "playlist"}{#key route.id}<Playlist id={route.id} />{/key}
    {:else}<p class="lost">There is nothing at this address. <a href="/">Go home</a></p>{/if}
  </main>
  {#if pane}<aside class="right panel" aria-label="Now playing"><NowPanel /></aside>{/if}
  {#if !phone || (route.page !== "now" && !silent)}<div class="player" class:panel={!phone}><PlayerBar {phone} /></div>{/if}
  {#if phone && route.page !== "now"}
    <nav class="places" aria-label="Places">
      {#each tabs as [to, label, icon] (to)}
        <a href={to} aria-current={tabOn(to) ? "page" : undefined}><span><Icon name={icon} size={23} /></span>{label}</a>
      {/each}
    </nav>
  {/if}
</div>
<MenuHost />
<CommandPalette />
<AskHost />
<div class="notice" role="status">{#if notices.text !== ""}<p>{notices.text}{#if notices.offer !== undefined}<button type="button" onclick={notices.accept}>{notices.offer.label}</button>{/if}</p>{/if}</div>

<style>
  .shell {
    display: grid;
    grid-template: "left view" minmax(0, 1fr) "player player" auto / 236px minmax(0, 1fr);
    gap: var(--gap-panes);
    height: 100dvh;
    padding: var(--gap-panes);
    /* A double click plays; it must not mark the page. Words stay copyable (Lyrics). */
    user-select: none;
  }
  .pane {
    grid-template: "left view right" minmax(0, 1fr) "player player player" auto / 236px minmax(0, 1fr) clamp(260px, 22vw, 340px);
  }
  .wide {
    grid-template: "left player" auto "left view" minmax(0, 1fr) / 236px minmax(0, 1fr);
  }
  .panel {
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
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
  .player {
    grid-area: player;
  }
  .phone {
    grid-template: "view" minmax(0, 1fr) "player" auto "places" auto / minmax(0, 1fr);
    gap: 0;
    padding: var(--safe-top) var(--safe-right) var(--safe-bottom) var(--safe-left);
    background: var(--panel);
  }
  .places {
    grid-area: places;
    display: flex;
    justify-content: space-around;
    padding: 6px 24px 8px;
  }
  .places a {
    display: grid;
    justify-items: center;
    align-content: center;
    gap: 2px;
    min-width: clamp(56px, 17vw, 64px);
    min-height: 48px;
    color: var(--ink-soft);
    font-size: 12px;
    font-weight: 600;
  }
  /* Android's own: a pill behind the icon of the place you are in. */
  .places span {
    display: grid;
    place-items: center;
    width: 58px;
    height: 30px;
    border-radius: 15px;
    transition: background-color 0.18s;
  }
  .places a:active span {
    background: var(--hover);
  }
  .places [aria-current] {
    color: var(--ink);
  }
  .places [aria-current] span {
    background: color-mix(in oklab, var(--accent) 24%, transparent);
    color: var(--accent);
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
    padding: 28px;
  }
  .lost a {
    text-decoration: underline;
  }
  .notice p {
    position: fixed;
    z-index: 30;
    left: 50%;
    bottom: calc(140px + var(--safe-bottom));
    max-width: min(90vw, 520px);
    padding: 11px 18px;
    border-radius: 22px;
    background: var(--ink);
    color: var(--panel);
    font-weight: 600;
    translate: -50% 0;
  }
  .notice button {
    margin-inline-start: 16px;
    font-weight: 700;
    text-decoration: underline;
  }
</style>
