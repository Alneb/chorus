// What the terminal and the apps show by the same rules (client-core's sorting.rs, lyrics.rs and
// format.rs), written again for the browser [G-339]. Both sides are tested against
// crates/chorus-client-core/tests/view-examples.json: change a rule there first.
import type { Track } from "./data";

export type ListKind = "library" | "playlists" | "playlist" | "artist" | "search" | "discover" | "album" | "history" | "loved" | "device" | "downloads";
export type Order = "own" | "title" | "artist" | "album" | "year" | "length" | "added" | "made" | "owner" | "songs" | "plays" | "rating";
export interface Choice {
  by: Order;
  reversed: boolean;
}
/** What a row can be sorted by. Leave out what it doesn't have. */
export type Keys = Partial<Record<"title" | "artist" | "album" | "owner", string | null>> &
  Partial<Record<"year" | "length" | "added" | "made" | "songs" | "plays" | "rating", number | null | undefined>>;

/** What any list of songs can be sorted by, after its own order. */
const SONGS: readonly (readonly [Order, string])[] = [
  ["title", "title"], ["artist", "artist"], ["album", "album"],
  ["year", "year"], ["length", "length"], ["plays", "how often you played it"], ["rating", "your rating"],
];

/** Each list's orders under their names, its default first. */
const ORDERS: Record<ListKind, readonly (readonly [Order, string])[]> = {
  library: [["artist", "artist"], ["added", "when it was added"], ["year", "year"]],
  playlists: [["title", "name"], ["added", "last song added"], ["made", "when it was made"], ["songs", "number of songs"], ["owner", "owner"]],
  playlist: [
    ["own", "the playlist's order"], ["title", "title"], ["artist", "artist"], ["album", "album"],
    ["year", "year"], ["length", "length"], ["added", "when it was added"],
    ["plays", "how often you played it"], ["rating", "your rating"],
  ],
  artist: [["year", "year"], ["title", "title"], ["added", "when it was added"], ["songs", "number of songs"]],
  search: [["own", "best match"], ...SONGS],
  discover: [["own", "best match"], ["title", "title"], ["artist", "artist"], ["album", "album"], ["length", "length"]],
  album: [
    ["own", "the album's order"], ["title", "title"], ["artist", "artist"], ["length", "length"],
    ["plays", "how often you played it"], ["rating", "your rating"],
  ],
  history: [["own", "when you played it"], ["title", "title"], ["artist", "artist"], ["album", "album"], ["length", "length"]],
  loved: [["own", "when you loved it"], ...SONGS],
  device: [["own", "as it came here"], ...SONGS],
  downloads: [["own", "newest first"], ...SONGS],
};

/** What an order's two directions mean, the one it starts in first. */
const WAYS: Record<Order, readonly [string, string]> = {
  own: ["", "reversed"],
  title: ["A–Z", "Z–A"],
  artist: ["A–Z", "Z–A"],
  album: ["A–Z", "Z–A"],
  owner: ["A–Z", "Z–A"],
  year: ["newest first", "oldest first"],
  added: ["newest first", "oldest first"],
  made: ["newest first", "oldest first"],
  length: ["shortest first", "longest first"],
  songs: ["most first", "fewest first"],
  plays: ["most first", "fewest first"],
  rating: ["best first", "lowest first"],
};
const STARTS_DESCENDING: ReadonlySet<Order> = new Set<Order>(["year", "added", "made", "songs", "plays", "rating"]);

/** The order a list starts in. */
export const OWN: Choice = { by: "own", reversed: false };

export function orders(list: ListKind): readonly Order[] {
  return ORDERS[list].map(([by]) => by);
}

/** What an order is called in a list ("when it was added"). */
export function orderName(list: ListKind, by: Order): string {
  return ORDERS[list].find(([o]) => o === by)?.[1] ?? by;
}

/** Choosing an order: another one starts its usual way, the same one again turns round. */
export function choose(now: Choice, by: Order): Choice {
  return { by, reversed: by === now.by && !now.reversed };
}

/** "by year, newest first"; nothing when it is the list's default. */
export function choiceLine(list: ListKind, { by, reversed }: Choice): string | undefined {
  if (!reversed && by === ORDERS[list][0]?.[0]) return undefined;
  const way = WAYS[by][reversed ? 1 : 0];
  return `by ${orderName(list, by)}${way === "" ? "" : `, ${way}`}`;
}

export function trackKeys(t: Track): Keys {
  return { title: t.title, artist: t.artist, album: t.album, year: t.year ?? null, length: t.duration_ms ?? null };
}

/** `rows` in the order chosen. Rows without the value come last both ways; ties keep the list's order. A name in another
 * script stands where `reads` says it does in Latin letters. */
export function arranged<T>(rows: readonly T[], keys: (row: T) => Keys, { by, reversed }: Choice, reads: (name: string) => string | undefined = () => undefined): T[] {
  if (by === "own") return reversed ? rows.toReversed() : [...rows];
  const turn = STARTS_DESCENDING.has(by) === reversed ? 1 : -1;
  const value = (k: Keys): string | number | undefined => {
    const v = k[by] ?? undefined;
    return typeof v === "string" ? textKey(reads(v) ?? v, by === "artist") : v;
  };
  return rows
    .map((row) => ({ row, v: value(keys(row)) }))
    .sort((a, b) => {
      if (a.v === b.v) return 0;
      if (a.v === undefined) return 1;
      if (b.v === undefined) return -1;
      return a.v < b.v ? -turn : turn;
    })
    .map(({ row }) => row);
}

/** Surely the same song, for leaving out a stream of one the library has: the same words, and the
 * same length to a few seconds. A live take or a remix says so in its title or lasts otherwise. */
export function sameSong(a: Keys, b: Keys): boolean {
  const same = (x: string | null | undefined, y: string | null | undefined, artist: boolean): boolean =>
    x !== null && x !== undefined && y !== null && y !== undefined && textKey(x, artist) === textKey(y, artist);
  const apart = Math.abs((a.length ?? NaN) - (b.length ?? NaN));
  return same(a.title, b.title, false) && same(a.artist, b.artist, true) && apart <= 4000;
}

/** chorus-domain's `sort_key`: no case, accents, signs, or an artist's article. Signs only: as written. */
function textKey(s: string, artist: boolean): string | undefined {
  // Upper case first: "ß" becomes "ss", as Rust's case folding has it.
  const folded = s.normalize("NFKC").toUpperCase().toLowerCase().replaceAll("ς", "σ").normalize("NFKC");
  const plain = folded.replace(/['\u2018\u2019\u02BC\u00B4`]/g, "").replaceAll("&", " and ");
  const words: string[] = [];
  let single = false;
  for (const [, gap = "", word = ""] of plain.matchAll(/([^\p{Alphabetic}\p{N}\p{M}]*)([\p{Alphabetic}\p{N}\p{M}]+)/gu)) {
    const alone = /^\P{M}$/u.test(word.replace(/\p{M}/gu, ""));
    // "R.E.M." is one word.
    if (alone && single && gap.includes(".")) words.push((words.pop() ?? "") + word);
    else words.push(word);
    single = alone;
  }
  if (artist && words.length > 1) {
    if (words[0] === "the") words.shift();
    else if (words.at(-1) === "the") words.pop();
  }
  const key = words.join(" ").normalize("NFD").replace(/\p{M}/gu, "") || s.trim().toLowerCase();
  return key === "" ? undefined : key;
}

/** How far ahead of its stamp a lyric line lights up. */
const LEAD_MS = 200;

/** The line being sung at `position`, -1 before the first. A positive `offset` is sooner. */
export function lineAt(starts: readonly number[], offset: number, position: number): number {
  const now = Math.max(0, position + offset + LEAD_MS);
  return starts.findLastIndex((at) => at <= now);
}

/** Where to seek so that the line starting at `start` is the one sung. */
export function lineStart(start: number, offset: number): number {
  return Math.max(0, start - offset);
}

/** `m:ss`, or `h:mm:ss` past an hour. Never rounds up to a second not yet reached. */
export function clock(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return "";
  const s = Math.floor(Math.max(0, ms) / 1000);
  const two = (n: number): string => String(n).padStart(2, "0");
  const [h, m] = [Math.floor(s / 3600), Math.floor(s / 60) % 60];
  return h > 0 ? `${String(h)}:${two(m)}:${two(s % 60)}` : `${String(m)}:${two(s % 60)}`;
}

/** The cover sizes the server makes (COVER-ART.md §Thumbnails; chorus-domain's `picture`). A wish
    is rounded up to one, so every view showing a cover at about the same size asks for the same
    URL and the browser's cache answers; above the largest, the original (no size at all). */
const COVER_EDGES = [64, 128, 256, 512, 1024] as const;

/** Which picture a server address means, whoever signed it and until when. One picture has several
    addresses: the app's mirror names it unsigned, the server signs it anew each week. */
export function pictureOf(url: string): string {
  const [path = url, query = ""] = url.split("?", 2);
  return [path, ...query.split("&").filter((p) => p !== "" && !/^(s|exp|sig)=/.test(p))].join("&");
}

export function coverEdge(px: number): number | undefined {
  return px > 0 ? COVER_EDGES.find((e) => e >= px) : undefined;
}
