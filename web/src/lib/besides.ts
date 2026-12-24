// A listen's own words beside the song they are taken for: how the two differ, and which texts ask
// the same thing. The rules only: besides.test.ts.
import type { Schemas } from "./api/client";
import { plain } from "./search.ts";

type Text = Pick<Schemas["TextDto"], "title" | "artist" | "release" | "duration_ms">;
type Song = Pick<Schemas["TrackDto"], "title" | "artist" | "album" | "duration_ms">;

/** Lengths this close are the same to the ear (the server's SAME_LENGTH_MS). */
export const SAME_LENGTH_MS = 2000;

/** Case, accents and signs aside, as a person compares two names. */
export const alike = (a: string, b: string): boolean => plain(a) === plain(b);

export interface Told {
  /** What speaks against it, the first thing to look at. */
  differs: string[];
  agrees: string[];
}

/** What makes another take of a song; anything else beside a title ("2011 Remaster") is the same one. */
const TAKES = /\b(live|remix|mix|dub|cover|acoustic|demo|instrumental|karaoke|slowed|reverb|sped|nightcore|edit|flip|bootleg|mashup|rework|unplugged|vivo|directo|concert|mono|stereo)\b/iu;
const BESIDE = /\b(remaster(ed)?|deluxe|edition|anniversary|bonus|official|oficial|video|audio|lyrics?|visualizer|hd|hq|feat|ft|featuring|with|from|ost|soundtrack|album version|original)\b/iu;
const GUEST = /\s(?:feat\.?|ft\.?|featuring)\s.*$/iu;

/** Who is named in a credit, each alone and all of it. */
const people = (credit: string): string[] => [credit, ...credit.split(/\s(?:feat\.?|ft\.?|featuring|&|x|and|with|y)\s|[,;/]\s?/iu)].map(plain).filter((n) => n !== "");

/** One credit names somebody of the other: "Ana Ruiz" and "Ana Ruiz feat. Leo Paz". */
function samePeople(a: string, b: string): boolean {
  const others = people(b);
  return people(a).some((x) => others.some((y) => x === y || ` ${x} `.includes(` ${y} `) || ` ${y} `.includes(` ${x} `)));
}

/** A title without what only stands beside it, and the take it names. */
function read(title: string, artist: string): { name: string; take: string } {
  const [head, ...rest] = title.split(": ");
  // "Composer: Suite…"
  let name = rest.length > 0 && head !== undefined && samePeople(head, artist) ? rest.join(": ") : title;
  const takes: string[] = [];
  for (;;) {
    const end = /\s*(?:\(([^()]*)\)|\[([^[\]]*)\]|\s[-–]\s([^-–]*))\s*$/u.exec(name);
    const said = end?.[1] ?? end?.[2] ?? end?.[3];
    if (end === null || said === undefined || end.index === 0) break;
    if (TAKES.test(said)) takes.push(plain(said));
    else if (!BESIDE.test(said)) break;
    name = name.slice(0, end.index);
  }
  return { name: plain(name.replace(GUEST, "")), take: takes.sort().join(" ") };
}

/** In Latin letters, or not. */
const latin = (text: string): boolean => !/[^\P{L}\p{Script=Latin}]/u.test(text);

/** Only what tells two songs apart is said to differ: a guest, a remaster or another album they are on
    doesn't. */
export function told(text: Text, song: Song): Told {
  const differs: string[] = [];
  const agrees: string[] = [];
  const [ours, theirs] = [read(text.title, `${text.artist}, ${song.artist}`), read(song.title, `${text.artist}, ${song.artist}`)];
  if (ours.name !== theirs.name && alike(text.title, song.artist) && alike(text.artist, song.title)) return { differs: ["title and artist the other way round"], agrees };
  if (ours.name !== theirs.name) differs.push(latin(text.title) === latin(song.title) ? "another name" : "a name in another script");
  else if (ours.take !== theirs.take) differs.push("another version");
  else agrees.push("name");
  if (samePeople(text.artist, song.artist)) agrees.push("artist");
  else differs.push(latin(text.artist) === latin(song.artist) ? "another artist" : "an artist in another script");
  if (typeof text.release === "string" && text.release !== "" && alike(text.release, song.album)) agrees.push("album");
  const [a, b] = [text.duration_ms ?? 0, song.duration_ms ?? 0];
  if (a > 0 && b > 0) {
    const d = b - a;
    if (Math.abs(d) <= SAME_LENGTH_MS) agrees.push("length");
    else differs.push(`${String(Math.round(Math.abs(d) / 1000))} s ${d > 0 ? "longer" : "shorter"}`);
  }
  return { differs, agrees };
}

/** Nothing at all speaks against it, not even the album, so one press may confirm it with the others like it. */
export function clear(text: Text, song: Song): boolean {
  const album = typeof text.release !== "string" || text.release === "" || song.album === "" || alike(text.release, song.album);
  return album && alike(text.title, song.title) && alike(text.artist, song.artist) && told(text, song).differs.length === 0;
}

/** Texts taken for one song are one question, where the first of them stands. */
export function together<T>(items: readonly T[], song: (t: T) => string | undefined): T[][] {
  const groups = new Map<string, T[]>();
  const out: T[][] = [];
  for (const t of items) {
    const id = song(t);
    const group = id === undefined ? undefined : groups.get(id);
    if (group !== undefined) { group.push(t); continue; }
    const made = [t];
    out.push(made);
    if (id !== undefined) groups.set(id, made);
  }
  return out;
}
