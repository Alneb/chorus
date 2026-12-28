// What the screens read from the server, each kept until the sync stream says it changed.
import { api, type Schemas } from "./api/client";
import { Kept as Answers } from "./kept";
import { EVERYTHING, type Changed } from "./staleness";
import { keepLast, lastOf } from "./lasting";
import { answered, broken } from "./trouble";
import { coverEdge } from "./view";

export { EVERYTHING, type Changed } from "./staleness";

export type Track = Schemas["TrackDto"];
export type Album = Schemas["AlbumDto"];
export type Artist = Schemas["ArtistDto"];
export type Group = Schemas["ReleaseGroupDto"];
export type Playlist = Schemas["PlaylistDto"];
export type Entry = Schemas["EntryDto"];
export type Order = "newest" | "name" | "artist" | "random" | "year" | "length" | "plays" | "rating";

/** The server refused, or could not be reached. The message is fit to show. */
export class Refused extends Error {
  constructor(
    message: string,
    readonly status: number,
    /** The server knows the question, and what it is about is not there. */
    readonly gone = false,
  ) {
    super(message);
  }
}

export interface Answer<T> {
  data?: T;
  error?: unknown;
  response: Response;
}

function said(error: unknown): string | undefined {
  if (typeof error === "object" && error !== null && "error" in error && typeof error.error === "string") {
    return error.error;
  }
  return undefined;
}

function refused(r: Answer<unknown>): Refused {
  const why = said(r.error);
  return new Refused(why ?? answered(r.response), r.response.status, why !== undefined && r.response.status === 404);
}

/** The answer's data, or a `Refused` with what the server said. An operation whose success has no body doesn't
 *  compile here: that is `mustBeDone`'s. */
export function must<T>(r: Answer<T> & ([T] extends [undefined] ? never : unknown)): T {
  if (r.data === undefined) {
    throw refused(r);
  }
  return r.data;
}

/** Throws unless the answer was a success (for answers without a body). */
export function mustBeDone(r: Answer<unknown>): void {
  if (!r.response.ok) {
    throw refused(r);
  }
}

export function messageOf(e: unknown): string {
  return e instanceof Refused ? e.message : broken(e);
}

type Kind = "library" | "playlists" | "history";

/** `last`: what this device was told the last time, for a page to show until the answer is here. It may
    be days old: nothing that edits may start from it. */
interface Kept<K extends string, T> {
  (key: K): Promise<T>;
  last: (key: K) => Promise<T | undefined>;
}

const forgetters: { kind: Kind; forget: (changed: Changed) => boolean }[] = [];

/** One request per key until `forget(kind)` drops it; a failed one is asked again next time.
    `listing`: the answer lists what exists, so new rows make it stale (see `stale`).
    `lasting`: a name under which the last answers stay on this device, for `last`.
    `partly`: an answer that wasn't whole yet: whoever asks again asks anew. */
export function kept<K extends string, T>(kind: Kind, load: (key: K) => Promise<T>, { listing = false, lasting, partly }: { listing?: boolean; lasting?: string; partly?: (value: T) => boolean } = {}): Kept<K, T> {
  const told = lasting === undefined ? {} : { told: (key: string, value: T) => { keepLast(`${lasting} ${key}`, value); } };
  const answers = new Answers(load, { listing, ...(partly === undefined ? {} : { partly }), ...told });
  forgetters.push({ kind, forget: (changed) => answers.forget(changed) });
  return Object.assign((key: K) => answers.ask(key), { last: (key: K) => (lasting === undefined ? Promise.resolve(undefined) : lastOf<T>(`${lasting} ${key}`)) });
}

/** Whether any kept answer was dropped. */
export function forget(kind: Kind, changed: Changed = EVERYTHING): boolean {
  let dropped = false;
  for (const f of forgetters) if (f.kind === kind) dropped = f.forget(changed) || dropped;
  return dropped;
}

export const album = kept("library", async (id: Schemas["ReleaseUid"]) =>
  must(await api.GET("/api/library/albums/{id}", { params: { path: { id } } })),
  { lasting: "album" },
);

export const artist = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/library/artists/{id}", { params: { path: { id } } })),
  { lasting: "artist" },
);

/** One edition, with the release group (the album as a whole) it belongs to. */
export const edition = kept("library", async (id: Schemas["ReleaseUid"]) =>
  must(await api.GET("/api/library/releases/{id}", { params: { path: { id } } })),
  { lasting: "edition" },
);

export const group = kept("library", async (id: Schemas["ReleaseGroupUid"]) =>
  must(await api.GET("/api/library/release-groups/{id}", { params: { path: { id } } })),
);

export const groupInfo = kept("library", async (id: Schemas["ReleaseGroupUid"]) =>
  must(await api.GET("/api/library/release-groups/{id}/info", { params: { path: { id } } })),
  { lasting: "groupInfo" },
);

/** The story of a song; empty for most. */
export const songInfo = kept("library", async (id: Schemas["RecordingUid"]) =>
  must(await api.GET("/api/library/recordings/{id}/info", { params: { path: { id } } })),
);

export const profile = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/library/artists/{id}/profile", { params: { path: { id } } })),
  { lasting: "profile" },
);

export const artistInfo = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/library/artists/{id}/info", { params: { path: { id } } })),
  { lasting: "artistInfo" },
);

/** Discogs' pages: its terms let nobody keep them, so each is asked for when it is shown. */
export async function discogsPage(at: string): Promise<Schemas["DiscogsPage"]> {
  return must(await api.GET("/api/discogs/{kind}/{id}", { params: { path: discogsAt(at) } }));
}

export async function discogsList(at: string, page: number): Promise<Schemas["DiscogsList"]> {
  return must(await api.GET("/api/discogs/{kind}/{id}/list", { params: { path: discogsAt(at), query: { page } } }));
}

export async function discogsSearch(q: string, page: number): Promise<Schemas["DiscogsList"]> {
  return must(await api.GET("/api/discogs/search", { params: { query: { q, page } } }));
}

function discogsAt(at: string): { kind: string; id: number } {
  const [kind = "", id = ""] = at.split("/");
  return { kind, id: Number(id) };
}

export const copies = kept("library", async (id: Schemas["RecordingUid"]) =>
  must(await api.GET("/api/library/recordings/{id}/copies", { params: { path: { id } } })).copies,
);

export const recording = kept("library", async (id: Schemas["RecordingUid"]) =>
  must(await api.GET("/api/library/recordings/{id}", { params: { path: { id } } })),
  { lasting: "recording" },
);

/** Who took part in an album and its songs, by Discogs' public file. */
export const albumPeople = kept("library", async (id: Schemas["ReleaseUid"]) =>
  must(await api.GET("/api/library/releases/{id}/people", { params: { path: { id } } })),
);

/** How loud a song is along its length; empty when there is nothing to draw, or nothing yet (`coming`). */
export const waveform = kept("library", async (id: Schemas["TrackUid"]) =>
  must(await api.GET("/api/library/tracks/{id}/waveform", { params: { path: { id } } })),
  { partly: (w) => w.coming === true },
);

const fileShelf = kept(
  "library",
  async (order: Order) => must(await api.GET("/api/library/albums", { params: { query: { order, limit: 24 } } })).items,
  { listing: true, lasting: "albumShelf" },
);

/** A shelf of the library's albums. Whoever has none as files, as every guest, sees what they love and stream: asked for
 *  each time, for a heart pressed a moment ago belongs on it. */
export async function albumShelf(order: Order): Promise<Album[]> {
  const files = await fileShelf(order);
  if (files.length > 0) return files;
  return must(await api.GET("/api/library/albums", { params: { query: { order, limit: 24, all: true } } })).items;
}
/** What the shelf showed last; not that it was empty, which may be over. */
export async function lastShelf(order: Order): Promise<Album[] | undefined> {
  const last = await fileShelf.last(order);
  return last === undefined || last.length === 0 ? undefined : last;
}

/** The rows of one page of the library's grids. */
export const GRID = 60;
/** The albums of a grid: all in an order, the loved ones that aren't here, or those of some years. */
export type AlbumList = Order | "saved" | `${number}-${number}`;

const isOrder = (list: string): list is Order => !list.includes("-") && list !== "saved";
function yearsOf(list: string): { from: number; to: number } {
  const [from = 0, to = 9999] = list.split("-").map(Number);
  return { from, to };
}

/** A list of the whole library ("all "), or of what the server has as files. */
type Listed<T extends string> = T | `all ${T}`;

async function albumRows(asked: Listed<AlbumList>, offset: number): Promise<Album[]> {
  const all = asked.startsWith("all ");
  const list = all ? asked.slice(4) : asked;
  const which = list === "saved" ? { saved: true } : { ...(isOrder(list) ? { order: list } : yearsOf(list)), all };
  return must(await api.GET("/api/library/albums", { params: { query: { ...which, limit: GRID, offset } } })).items;
}
const artistRows = async (offset: number, all: boolean): Promise<Artist[]> =>
  must(await api.GET("/api/library/artists", { params: { query: { limit: GRID, offset, all } } })).items;

const firstAlbums = kept("library", (list: Listed<AlbumList>) => albumRows(list, 0), { listing: true, lasting: "gridAlbums" });
const firstArtists = kept<"all" | "server", Artist[]>("library", (which) => artistRows(0, which === "all"), { listing: true, lasting: "gridArtists" });

/** A page of a grid; its first is kept, except of a random order, which is another each time. */
export const gridAlbums = Object.assign(
  (list: Listed<AlbumList>, offset: number) => (offset === 0 && !list.endsWith("random") ? firstAlbums(list) : albumRows(list, offset)),
  { last: (list: Listed<AlbumList>) => (list.endsWith("random") ? Promise.resolve(undefined) : firstAlbums.last(list)) },
);
export const gridArtists = Object.assign(
  (offset: number, all: boolean) => (offset === 0 ? firstArtists(all ? "all" : "server") : artistRows(offset, all)),
  { last: (all: boolean) => firstArtists.last(all ? "all" : "server") },
);

async function labelRows(name: string, offset: number): Promise<Album[]> {
  return must(await api.GET("/api/labels/albums", { params: { query: { name, limit: GRID, offset } } })).items;
}
const firstOnLabel = kept("library", (name: string) => labelRows(name, 0), { listing: true, lasting: "labelAlbums" });
/** A page of the albums on a label, the latest first. */
export const labelAlbums = Object.assign(
  (name: string, offset: number) => (offset === 0 ? firstOnLabel(name) : labelRows(name, offset)),
  { last: (name: string) => firstOnLabel.last(name) },
);

/** A series, with the albums of it that are here by their numbers. */
export const series = kept("library", async (id: string) => must(await api.GET("/api/series/{id}", { params: { path: { id } } })), { lasting: "series" });

/** An album or artist in full, by its address: ours, a service’s or a catalogue’s. */
export const fullAlbum = kept("library", async (at: string) => must(await api.GET("/api/discover/album", { params: { query: { at } } })), { lasting: "fullAlbum" });
export const fullArtist = kept("library", async (at: string) => must(await api.GET("/api/discover/artist", { params: { query: { at } } })), { lasting: "fullArtist", partly: (a) => !a.complete });
/** The songs they are named on that stand on other people's albums. */
export const appearsOn = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/library/artists/{id}/appears-on", { params: { path: { id } } })),
  { lasting: "appearsOn" },
);

/** Bands and members first, then who the same people play; most aren't here. */
export const relatedArtists = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/discover/artists/{id}/related", { params: { path: { id }, query: { limit: 20 } } })),
  { lasting: "relatedArtists" },
);

/** The songs an artist is known for, the best known first. */
export const artistSongs = kept("library", async (at: string) => must(await api.GET("/api/discover/artist/songs", { params: { query: { at } } })), { lasting: "artistSongs" });

/** The whole concerts of an artist on YouTube. */
export const concerts = kept("library", async (name: string) => must(await api.GET("/api/discover/concerts", { params: { query: { name } } })), { lasting: "concerts" });

/** What there is to read about an artist or album that isn’t here. The server may know it only once the page itself was asked for. */
export const foundArtistInfo = kept("library", async (at: string) => must(await api.GET("/api/discover/artist/info", { params: { query: { at } } })), { lasting: "foundArtistInfo" });
export const foundAlbumInfo = kept("library", async (at: string) => must(await api.GET("/api/discover/album/info", { params: { query: { at } } })), { lasting: "foundAlbumInfo" });

/** A song on the streaming services: asked of every provider, so kept until the song changes. */
export const versions = kept("library", async (id: Schemas["RecordingUid"]) =>
  must(await api.GET("/api/library/recordings/{id}/versions", { params: { path: { id } } })),
);

const genreLists = kept<"all", Schemas["GenreDto"][]>("library", async () => must(await api.GET("/api/genres")), { listing: true });
export const genres = (): Promise<Schemas["GenreDto"][]> => genreLists("all");
/** The genres somebody hid: only curators may ask. */
const hiddenLists = kept<"all", Schemas["GenreDto"][]>("library", async () => must(await api.GET("/api/genres/hidden")), { listing: true });
export const hiddenGenres = (): Promise<Schemas["GenreDto"][]> => hiddenLists("all");
const composerLists = kept<"all", Schemas["ComposerDto"][]>("library", async () => must(await api.GET("/api/composers")), { listing: true });
export const composers = (): Promise<Schemas["ComposerDto"][]> => composerLists("all");

/** The songs of one genre, shuffled, for a queue that goes on. */
export const everythingOf = async (genre: Schemas["GenreUid"]): Promise<Schemas["TrackUid"][]> =>
  must(await api.GET("/api/library/shuffled", { params: { query: { genre } } })).tracks;

/** The whole library, shuffled: its first songs. Played as such, the server deals the others while it plays. */
export const everything = async (): Promise<{ from: Schemas["ContextRef"]; tracks: Schemas["TrackUid"][] }> => {
  const { tracks } = must(await api.GET("/api/library/shuffled", { params: { query: { size: 300 } } }));
  return { from: { kind: "library", whole: true }, tracks };
};

/** What the server has as files, in any order. */
export const everyFile = async (): Promise<Schemas["TrackUid"][]> => must(await api.GET("/api/library/track-ids", { params: { query: {} } })).tracks;

/** A radio among artists who belong together: it begins from some of them, others each time. */
export const startRadioAmong = async (artists: Schemas["ArtistUid"][]): Promise<Schemas["RadioPlan"]> => must(await api.POST("/api/radio", { body: { artists } }));
/** A radio around a song, album, artist or playlist: its first songs. Once they are the queue, the server keeps it going. */
/** Around `item`, or without one new music from every side of the taste. */
export const startRadio = async (item?: string): Promise<Schemas["RadioPlan"]> => must(await api.POST("/api/radio", { body: item === undefined ? {} : { item } }));

const playlistLists = kept<"all", Schemas["PlaylistList"]>("playlists", async () => must(await api.GET("/api/playlists")), { lasting: "playlistLists" });
export const playlists = Object.assign((): Promise<Schemas["PlaylistList"]> => playlistLists("all"), { last: () => playlistLists.last("all") });

export const playlist = kept("playlists", async (id: Schemas["PlaylistUid"]) =>
  must(await api.GET("/api/playlists/{id}", { params: { path: { id } } })),
  { lasting: "playlist" },
);

const listenLists = kept<"recent", Schemas["ListenDto"][]>("history", async () =>
  must(await api.GET("/api/listens", { params: { query: { limit: 500 } } })),
);
/** What you play now, on any client. Never kept: it is true for one song. */
export const playingNow = async (): Promise<Schemas["NowOut"]> => must(await api.GET("/api/listens/now"));

/** The newest 500 listens, newest first. */
export const recentListens = (): Promise<Schemas["ListenDto"][]> => listenLists("recent");

export type HeardAlbum = Schemas["HeardAlbum"];

/** The albums played last; those played most this month; the all-time favourites. */
export const heardAlbums = kept("history", async (which: "recent" | "month" | "ever") => {
  const query = {
    recent: { by: "recent", limit: 6 },
    month: { by: "most", days: 30, limit: 24 },
    ever: { by: "most", limit: 200 },
  } as const;
  return must(await api.GET("/api/listens/albums", { params: { query: query[which] } }));
}, { lasting: "heardAlbums" });

const monthSongs = kept<"month", Schemas["HeardSong"][]>("history", async () =>
  must(await api.GET("/api/listens/songs", { params: { query: { by: "most", days: 30, limit: 50 } } })),
);
/** The songs played most in the last 30 days, with how often. */
export const monthsSongs = (): Promise<Schemas["HeardSong"][]> => monthSongs("month");

/** The songs of an artist one played most, with how often. */
export const mostOf = kept("history", async (artist: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/listens/songs", { params: { query: { by: "most", artist, limit: 50 } } })),
{ lasting: "mostOf" });

const lastSongs = kept("history", async (limit: `${number}`) =>
  must(await api.GET("/api/listens/songs", { params: { query: { by: "recent", limit: Number(limit) } } })),
);
/** The songs played last, the last one first. */
export const heardLately = async (limit: number): Promise<Track[]> => (await lastSongs(`${limit}`)).map((s) => s.track);

/** `mine`: only what is in one's library. */
export const search = async (q: string, mine = false): Promise<Schemas["SearchResult"]> =>
  must(await api.GET("/api/search", { params: { query: { q, limit: 30, ...(mine ? { mine } : {}) } } }));

/** A signed URL stops working at its `exp`; a minute's margin covers the request itself. */
function stillSigned(url: string | null | undefined): boolean {
  if (url === null || url === undefined) return true;
  const exp = Number(new URL(url, window.location.origin).searchParams.get("exp"));
  return exp === 0 || exp > Date.now() + 60_000;
}

const known = new Map<string, Track>();

/** Remember tracks a page already showed, so the queue needn't ask for them. */
export function learn(tracks: readonly Track[]): void {
  for (const t of tracks) known.set(t.id, t);
}

/** A track of this song that some page showed already: its own page opens with it. */
export function seen(song: Schemas["RecordingUid"]): Track | undefined {
  return [...known.values()].find((t) => t.recording === song);
}

/** One track; asked again when its stream URL has run out or `fresh` is set. */
export async function track(id: Schemas["TrackUid"], fresh = false): Promise<Track> {
  const before = known.get(id);
  if (!fresh && before !== undefined && stillSigned(before.stream_url)) return before;
  // The player's next steps wait for this one: an answer that never comes mustn't hold them for good.
  const t = must(await api.GET("/api/library/tracks/{id}", { params: { path: { id } }, signal: AbortSignal.timeout(20_000) }));
  known.set(id, t);
  return t;
}

/** A cover at about `size` CSS pixels, for the screen's density, at one of the server's edges. */
export function sized(url: string, size: number): string {
  const edge = coverEdge(Math.ceil(size * Math.min(window.devicePixelRatio, 2)));
  return edge === undefined ? url : `${url}${url.includes("?") ? "&" : "?"}size=${String(edge)}`;
}
