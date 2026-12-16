// What the screens read from the server, each kept until the sync stream says it changed.
import { api, type Schemas } from "./api/client";
import { EVERYTHING, stale, idsIn, type Changed } from "./staleness";
import { coverEdge } from "./view";

export { EVERYTHING, type Changed } from "./staleness";

export type Track = Schemas["TrackDto"];
export type Album = Schemas["AlbumDto"];
export type Artist = Schemas["ArtistDto"];
export type Group = Schemas["ReleaseGroupDto"];
export type Playlist = Schemas["PlaylistDto"];
export type Entry = Schemas["EntryDto"];
export type Order = "newest" | "name" | "artist" | "random";

/** The server refused, or could not be reached. The message is fit to show. */
export class Refused extends Error {
  constructor(
    message: string,
    readonly status: number,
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

/** The answer's data, or a `Refused` with what the server said. */
export function must<T>(r: Answer<T>): T {
  if (r.data === undefined) {
    throw new Refused(said(r.error) ?? `The server answered ${String(r.response.status)}.`, r.response.status);
  }
  return r.data;
}

/** Throws unless the answer was a success (for answers without a body). */
export function mustBeDone(r: Answer<unknown>): void {
  if (!r.response.ok) {
    throw new Refused(said(r.error) ?? `The server answered ${String(r.response.status)}.`, r.response.status);
  }
}

export function messageOf(e: unknown): string {
  return e instanceof Refused ? e.message : "The server can't be reached.";
}

type Kind = "library" | "playlists" | "history";

/** A kept answer and the ids it shows, learnt once it arrives. */
interface Held<T> {
  answer: Promise<T>;
  shows?: ReadonlySet<string>;
}

const forgetters: { kind: Kind; forget: (changed: Changed) => boolean }[] = [];

/** One request per key until `forget(kind)` drops it; a failed one is asked again next time.
    `listing`: the answer lists what exists, so new rows make it stale (see `stale`). */
function kept<K extends string, T>(kind: Kind, load: (key: K) => Promise<T>, listing = false): (key: K) => Promise<T> {
  const held = new Map<K, Held<T>>();
  forgetters.push({
    kind,
    forget: (changed) => {
      let dropped = false;
      for (const [key, h] of held) {
        if (stale(key, h.shows, listing, changed)) dropped = held.delete(key) || dropped;
      }
      return dropped;
    },
  });
  return (key) => {
    const before = held.get(key);
    if (before !== undefined) return before.answer;
    const asked = load(key);
    const h: Held<T> = { answer: asked };
    held.set(key, h);
    asked.then(
      (value) => {
        h.shows = idsIn(value);
      },
      () => {
        if (held.get(key) === h) held.delete(key);
      },
    );
    return asked;
  };
}

/** Whether any kept answer was dropped. */
export function forget(kind: Kind, changed: Changed = EVERYTHING): boolean {
  let dropped = false;
  for (const f of forgetters) if (f.kind === kind) dropped = f.forget(changed) || dropped;
  return dropped;
}

export const album = kept("library", async (id: Schemas["ReleaseUid"]) =>
  must(await api.GET("/api/library/albums/{id}", { params: { path: { id } } })),
);

export const artist = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/library/artists/{id}", { params: { path: { id } } })),
);

/** One edition, with the release group (the album as a whole) it belongs to. */
export const edition = kept("library", async (id: Schemas["ReleaseUid"]) =>
  must(await api.GET("/api/library/releases/{id}", { params: { path: { id } } })),
);

export const group = kept("library", async (id: Schemas["ReleaseGroupUid"]) =>
  must(await api.GET("/api/library/release-groups/{id}", { params: { path: { id } } })),
);

export const groupInfo = kept("library", async (id: Schemas["ReleaseGroupUid"]) =>
  must(await api.GET("/api/library/release-groups/{id}/info", { params: { path: { id } } })),
);

export const profile = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/library/artists/{id}/profile", { params: { path: { id } } })),
);

export const artistInfo = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/library/artists/{id}/info", { params: { path: { id } } })),
);

export const copies = kept("library", async (id: Schemas["RecordingUid"]) =>
  must(await api.GET("/api/library/recordings/{id}/copies", { params: { path: { id } } })).copies,
);

export const recording = kept("library", async (id: Schemas["RecordingUid"]) =>
  must(await api.GET("/api/library/recordings/{id}", { params: { path: { id } } })),
);

/** How loud a song is along its length; empty when there is nothing to draw. */
export const waveform = kept("library", async (id: Schemas["TrackUid"]) =>
  must(await api.GET("/api/library/tracks/{id}/waveform", { params: { path: { id } } })).levels,
);

export const albumShelf = kept(
  "library",
  async (order: Order) => must(await api.GET("/api/library/albums", { params: { query: { order, limit: 24 } } })).items,
  true,
);

/** An album or artist in full, by its address: ours, a service’s or a catalogue’s. */
export const fullAlbum = kept("library", async (at: string) => must(await api.GET("/api/discover/album", { params: { query: { at } } })));
export const fullArtist = kept("library", async (at: string) => must(await api.GET("/api/discover/artist", { params: { query: { at } } })));
/** Bands and members first, then who the same people play; most aren't here. */
export const relatedArtists = kept("library", async (id: Schemas["ArtistUid"]) =>
  must(await api.GET("/api/discover/artists/{id}/related", { params: { path: { id }, query: { limit: 20 } } })),
);

/** The songs an artist is known for, the best known first. */
export const artistSongs = kept("library", async (at: string) => must(await api.GET("/api/discover/artist/songs", { params: { query: { at } } })));

/** A song on the streaming services: asked of every provider, so kept until the song changes. */
export const versions = kept("library", async (id: Schemas["RecordingUid"]) =>
  must(await api.GET("/api/library/recordings/{id}/versions", { params: { path: { id } } })),
);

const genreLists = kept<"all", Schemas["GenreDto"][]>("library", async () => must(await api.GET("/api/genres")), true);
export const genres = (): Promise<Schemas["GenreDto"][]> => genreLists("all");
const composerLists = kept<"all", Schemas["ComposerDto"][]>("library", async () => must(await api.GET("/api/composers")), true);
export const composers = (): Promise<Schemas["ComposerDto"][]> => composerLists("all");

/** Every song there is (or of one genre), shuffled, for a queue that goes on. */
export const everything = async (genre?: Schemas["GenreUid"]): Promise<Schemas["TrackUid"][]> =>
  must(await api.GET("/api/library/shuffled", { params: { query: genre === undefined ? {} : { genre } } })).tracks;

/** The library's songs in this order, and where `song` is among them: a queue that goes on past the
    rows read so far. `from`: how many rows come before it. */
export async function around(song: Schemas["TrackUid"], from: number, order: Exclude<Order, "random">): Promise<{ tracks: Schemas["TrackUid"][]; at: number } | undefined> {
  const got = await api.GET("/api/library/track-ids", { params: { query: { order, offset: Math.max(0, from - 1000) } } }).catch(() => undefined);
  const tracks = got?.data?.tracks ?? [];
  const at = tracks.indexOf(song);
  return at < 0 ? undefined : { tracks, at };
}

const playlistLists = kept<"all", Schemas["PlaylistList"]>("playlists", async () => must(await api.GET("/api/playlists")));
export const playlists = (): Promise<Schemas["PlaylistList"]> => playlistLists("all");

export const playlist = kept("playlists", async (id: Schemas["PlaylistUid"]) =>
  must(await api.GET("/api/playlists/{id}", { params: { path: { id } } })),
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
});

const monthSongs = kept<"month", Schemas["HeardSong"][]>("history", async () =>
  must(await api.GET("/api/listens/songs", { params: { query: { by: "most", days: 30, limit: 50 } } })),
);
/** The songs played most in the last 30 days, with how often. */
export const monthsSongs = (): Promise<Schemas["HeardSong"][]> => monthSongs("month");

export const search = async (q: string): Promise<Schemas["SearchResult"]> =>
  must(await api.GET("/api/search", { params: { query: { q, limit: 30 } } }));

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

/** One track; asked again when its stream URL has run out or `fresh` is set. */
export async function track(id: Schemas["TrackUid"], fresh = false): Promise<Track> {
  const before = known.get(id);
  if (!fresh && before !== undefined && stillSigned(before.stream_url)) return before;
  const t = must(await api.GET("/api/library/tracks/{id}", { params: { path: { id } } }));
  known.set(id, t);
  return t;
}

/** A cover at about `size` CSS pixels, for the screen's density, at one of the server's edges. */
export function sized(url: string, size: number): string {
  const edge = coverEdge(Math.ceil(size * Math.min(window.devicePixelRatio, 2)));
  return edge === undefined ? url : `${url}${url.includes("?") ? "&" : "?"}size=${String(edge)}`;
}
