// The address bar is the only state of where the user is. Places, not screens (STYLE.md §5).
import { step } from "./steps";
import { menu } from "./ui/menu.svelte";
import type { Schemas } from "./api/client";
import { motionOf, moved } from "./motion";

export type Route =
  | { page: "home" | "search" | "albums" | "artists" | "songs" | "loved" | "history" | "playlists" | "now" | "settings" | "marks" | "links" | "stats" | "map" | "learned" | "wrapped" | "recap" | "genres" | "composers" | "server" | "tidy" | "downloads" | "device" | "wanted" }
  /** The player with the queue, the words or the facts over it (a phone). */
  | { page: "now"; more: true }
  /** Settings on one of its tabs (`/settings` is the look). */
  | { page: "settings"; tab: SettingsTab }
  /** Tidy up on one of its tabs (`/tidy` is what needs you). */
  | { page: "tidy"; tab: TidyTab }
  /** The Server page on one of its tabs (`/server` is the Library tab). */
  | { page: "server"; tab: Schemas["ServerTab"] }
  | { page: "album"; id: Schemas["ReleaseUid"] }
  | { page: "artist"; id: Schemas["ArtistUid"] }
  | { page: "playlist"; id: Schemas["PlaylistUid"] }
  | { page: "folder"; id: Schemas["PlaylistFolderUid"] }
  | { page: "song"; id: Schemas["RecordingUid"] }
  | { page: "genre"; id: Schemas["GenreUid"] }
  | { page: "composer"; id: Schemas["ArtistUid"] }
  /** A record label, by its name. */
  | { page: "label"; name: string }
  /** A series of albums, by its MusicBrainz id. */
  | { page: "series"; id: string }
  | { page: "edit"; of: Schemas["LibraryRef"] }
  /** An album or artist in full by its address anywhere: `ytmusic:…`, `musicbrainz:…`. */
  /** The plays having these words. */
  | { page: "history"; find: string }
  | { page: "found"; what: "album" | "artist"; at: string }
  /** A page of Discogs: `master/7`, `search/some words`. */
  | { page: "discogs"; at: string }
  | { page: "lost" };

export const SETTINGS_TABS = ["look", "playing", "history", "apps", "services", "account"] as const;
export type SettingsTab = (typeof SETTINGS_TABS)[number];
export const TIDY_TABS = ["todo", "changes", "missing", "names", "files", "sources"] as const;
export type TidyTab = (typeof TIDY_TABS)[number];
const SERVER_TABS: readonly Schemas["ServerTab"][] = ["library", "people", "sources", "settings", "activity"];

const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
/** The address names the kind of thing, so a uuid there is an id of that kind. */
// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- the caller names the kind
function isUid<U extends string>(s: string): s is U {
  return UUID.test(s);
}

const PLAIN = ["search", "albums", "artists", "songs", "loved", "history", "playlists", "now", "settings", "marks", "links", "stats", "map", "learned", "recap", "wrapped", "genres", "composers", "server", "tidy", "downloads", "device", "wanted"] as const;

/** A hand-typed address may hold a stray `%`. */
function decoded(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

export function parse(path: string): Route {
  const [first = "", second = "", third = ""] = path.split("/").filter((p) => p !== "");
  if (first === "") return { page: "home" };
  // It was a page of its own; now it is what Search shows before a word is typed.
  if (first === "discover") return { page: "search" };
  if (second === "") {
    const plain = PLAIN.find((p) => p === first);
    return plain === undefined ? { page: "lost" } : { page: plain };
  }
  if (first === "now" && second === "more") return { page: "now", more: true };
  const tab = SERVER_TABS.find((t) => t === second);
  if (first === "server" && tab !== undefined) return { page: "server", tab };
  const mine = SETTINGS_TABS.find((t) => t === second);
  if (first === "settings" && mine !== undefined) return { page: "settings", tab: mine };
  const tidy = TIDY_TABS.find((t) => t === second);
  if (first === "tidy" && tidy !== undefined) return { page: "tidy", tab: tidy };
  if (first === "album" && isUid<Schemas["ReleaseUid"]>(second)) return { page: "album", id: second };
  if (first === "artist" && isUid<Schemas["ArtistUid"]>(second)) return { page: "artist", id: second };
  if (first === "playlist" && isUid<Schemas["PlaylistUid"]>(second)) return { page: "playlist", id: second };
  if (first === "folder" && isUid<Schemas["PlaylistFolderUid"]>(second)) return { page: "folder", id: second };
  if (first === "song" && isUid<Schemas["RecordingUid"]>(second)) return { page: "song", id: second };
  if (first === "composer" && isUid<Schemas["ArtistUid"]>(second)) return { page: "composer", id: second };
  if (first === "genre" && isUid<Schemas["GenreUid"]>(second)) return { page: "genre", id: second };
  if (first === "label") return { page: "label", name: decoded(second) };
  if (first === "series" && UUID.test(second)) return { page: "series", id: second };
  if (first === "history") return { page: "history", find: decoded(second) };
  if (first === "found" && (second === "album" || second === "artist") && third !== "") return { page: "found", what: second, at: decoded(third) };
  if (first === "discogs") return second === "search" || /^\d+$/.test(third) ? { page: "discogs", at: `${second}/${decoded(third)}` } : { page: "lost" };
  if (first === "edit") {
    if (second === "recording" && isUid<Schemas["RecordingUid"]>(third)) return { page: "edit", of: { kind: second, id: third } };
    if (second === "release" && isUid<Schemas["ReleaseUid"]>(third)) return { page: "edit", of: { kind: second, id: third } };
    if (second === "release_group" && isUid<Schemas["ReleaseGroupUid"]>(third)) return { page: "edit", of: { kind: second, id: third } };
    if (second === "artist" && isUid<Schemas["ArtistUid"]>(third)) return { page: "edit", of: { kind: second, id: third } };
    if (second === "genre" && isUid<Schemas["GenreUid"]>(third)) return { page: "edit", of: { kind: second, id: third } };
  }
  return { page: "lost" };
}

export function href(r: Route): string {
  if (r.page === "home") return "/";
  if (r.page === "edit") return `/edit/${r.of.kind}/${r.of.id}`;
  if (r.page === "now") return "more" in r ? "/now/more" : "/now";
  if (r.page === "settings" && "tab" in r) return r.tab === "look" ? "/settings" : `/settings/${r.tab}`;
  if (r.page === "tidy" && "tab" in r) return r.tab === "todo" ? "/tidy" : `/tidy/${r.tab}`;
  if (r.page === "server" && "tab" in r) return r.tab === "library" ? "/server" : `/server/${r.tab}`;
  if (r.page === "discogs") return `/discogs/${r.at.split("/", 1)[0] ?? ""}/${encodeURIComponent(r.at.slice(r.at.indexOf("/") + 1))}`;
  if (r.page === "history" && "find" in r) return `/history/${encodeURIComponent(r.find)}`;
  if (r.page === "label") return `/label/${encodeURIComponent(r.name)}`;
  if (r.page === "found") return `/found/${r.what}/${encodeURIComponent(r.at)}`;
  return "id" in r ? `/${r.page}/${r.id}` : `/${r.page}`;
}

class Router {
  path = $state(window.location.pathname);
  route = $derived(parse(this.path));
  /** Scroll positions by history entry, so Back returns to the same place. */
  #tops = new Map<string, number>();
  #entry: string = crypto.randomUUID();
  /** The place a page is being put back to, while it may still be too short for it. */
  #goal: number | undefined;

  constructor() {
    history.replaceState({ entry: this.#entry }, "");
    window.addEventListener("popstate", (e) => {
      // Back closes an open menu and stays on the page.
      if (menu.items.length > 0) {
        menu.close();
        history.pushState({ entry: this.#entry }, "", this.path);
        return;
      }
      this.#remember();
      const state: unknown = e.state;
      const entry =
        typeof state === "object" && state !== null && "entry" in state && typeof state.entry === "string"
          ? state.entry
          : crypto.randomUUID();
      this.#entry = entry;
      const to = window.location.pathname;
      moved(motionOf(this.path, to, true), () => { this.path = to; });
    });
  }

  #remember(): void {
    const view = document.querySelector("[data-view]");
    if (view !== null) this.#tops.set(this.#entry, this.#goal ?? view.scrollTop);
  }

  placing = (top: number | undefined): void => { this.#goal = top; };

  /** Where the page was when it was last left. */
  get top(): number {
    return this.#tops.get(this.#entry) ?? 0;
  }

  /** Another address for the page shown now: going back skips the old one. */
  instead(to: Route): void {
    this.path = href(to);
    history.replaceState({ entry: this.#entry }, "", this.path);
  }

  go(to: Route | string): void {
    const path = typeof to === "string" ? to : href(to);
    if (path === this.path) return;
    step(`to ${path}`);
    this.#remember();
    this.#entry = crypto.randomUUID();
    history.pushState({ entry: this.#entry }, "", path);
    moved(motionOf(this.path, path, false), () => { this.path = path; });
  }

  /** Plain clicks on our own links stay in the page. */
  follow = (e: MouseEvent): void => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    const link = e.target instanceof Element ? e.target.closest("a") : null;
    if (link?.origin !== window.location.origin || link.target !== "" || link.download !== "") return;
    if (parse(link.pathname).page === "lost") return;
    e.preventDefault();
    this.go(link.pathname);
  };
}

export const router = new Router();
