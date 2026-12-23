// How the search page arranges the library's answers, pure: the one thing most likely meant, then
// the rest with what carries the words as its whole name first. The server ranks by words alone,
// which puts "The Queen Is Dead" before Queen's own albums for "queen".
import type { Album, Artist, Track } from "./data";

type Named = Pick<Artist, "name">;
type NamedAlbum = Pick<Album, "name" | "artist">;
type NamedSong = Pick<Track, "title" | "artist">;

export type Top<A = Artist, B = Album, S = Track> = { kind: "artist"; artist: A } | { kind: "album"; album: B } | { kind: "song"; song: S };

/** Letters and digits only, without accents: "Beyoncé!" is "beyonce". */
export function plain(text: string): string {
  return text
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLocaleLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
}

/** The lists with every word of `words` at the start of one of their name's. */
export function namedLists<L extends { name: string }>(words: string, lists: readonly L[]): L[] {
  const asked = plain(words).split(" ").filter((w) => w !== "");
  return asked.length === 0 ? [] : lists.filter((l) => { const name = plain(l.name).split(" "); return asked.every((q) => name.some((w) => w.startsWith(q))); });
}

/** Whether every word of `words` is somewhere in `text`; "r&b" is one word. */
export function says(words: string, text: string): boolean {
  const all = plain(text);
  return words.split(/\s+/).every((w) => all.includes(plain(w)));
}

/** Songs having every word of `words` in their title, artist or album. */
export const hasWords = (words: string, t: Pick<Track, "title" | "artist" | "album">): boolean => says(words, `${t.title} ${t.artist} ${t.album}`);

interface Found<A, B, S> {
  artists: readonly A[];
  albums: readonly B[];
  tracks: readonly S[];
}

/** `names` in the order they count: the first rows are those whose first name is the words. */
function lifted<T>(rows: readonly T[], q: string, names: (row: T) => readonly string[]): T[] {
  const rank = (row: T): number => {
    const at = names(row).findIndex((n) => plain(n) === q);
    return at < 0 ? Infinity : at;
  };
  return rows
    .map((row, i) => ({ row, i, r: rank(row) }))
    .sort((a, b) => (a.r === b.r ? a.i - b.i : a.r - b.r))
    .map((x) => x.row);
}

export function arrangedFor<A extends Named, B extends NamedAlbum, S extends NamedSong>(
  words: string,
  found: Found<A, B, S>,
): { top: Top<A, B, S> | undefined; artists: A[]; albums: B[]; tracks: S[] } {
  const q = plain(words);
  const artists = lifted(found.artists, q, (a) => [a.name]);
  const albums = lifted(found.albums, q, (a) => [a.name, a.artist]);
  const tracks = lifted(found.tracks, q, (t) => [t.title, t.artist]);
  return { top: topOf(q, artists, albums, tracks), artists, albums, tracks };
}

function topOf<A extends Named, B extends NamedAlbum, S extends NamedSong>(
  q: string,
  [artist]: readonly A[],
  [album]: readonly B[],
  [song]: readonly S[],
): Top<A, B, S> | undefined {
  const named = (name: string | undefined, whole: boolean): boolean =>
    name !== undefined && (whole ? plain(name) === q : q.length > 2 && plain(name).startsWith(q));
  for (const whole of [true, false]) {
    if (artist !== undefined && named(artist.name, whole)) return { kind: "artist", artist };
    if (album !== undefined && named(album.name, whole)) return { kind: "album", album };
    if (song !== undefined && named(song.title, whole)) return { kind: "song", song };
  }
  if (song !== undefined) return { kind: "song", song };
  if (album !== undefined) return { kind: "album", album };
  return artist === undefined ? undefined : { kind: "artist", artist };
}
