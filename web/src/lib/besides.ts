// A listen's own words beside the song they are taken for: how the two differ, and which texts ask
// the same thing. The rules only: besides.test.ts.
import type { Schemas } from "./api/client";

type Text = Pick<Schemas["TextDto"], "title" | "artist" | "release" | "duration_ms">;
type Song = Pick<Schemas["TrackDto"], "title" | "artist" | "album" | "duration_ms">;

/** Lengths this close are the same to the ear (the server's SAME_LENGTH_MS). */
const SAME_LENGTH_MS = 2000;

/** Case, accents and signs aside, as a person compares two names. */
const plain = (s: string): string => s.normalize("NFKD").replaceAll(/\p{M}/gu, "").toLowerCase().replaceAll(/[^\p{L}\p{N}]+/gu, " ").trim();
const alike = (a: string, b: string): boolean => plain(a) === plain(b);

export interface Told {
  /** What speaks against it, the first thing to look at. */
  differs: string[];
  agrees: string[];
}

export function told(text: Text, song: Song): Told {
  const differs: string[] = [];
  const agrees: string[] = [];
  (alike(text.title, song.title) ? agrees : differs).push(alike(text.title, song.title) ? "name" : "another name");
  (alike(text.artist, song.artist) ? agrees : differs).push(alike(text.artist, song.artist) ? "artist" : "another artist or spelling");
  if (typeof text.release === "string" && text.release !== "" && song.album !== "") {
    if (alike(text.release, song.album)) agrees.push("album");
    else differs.push("another album");
  }
  const [a, b] = [text.duration_ms ?? 0, song.duration_ms ?? 0];
  if (a > 0 && b > 0) {
    const d = b - a;
    if (Math.abs(d) <= SAME_LENGTH_MS) agrees.push("length");
    else differs.push(`${String(Math.round(Math.abs(d) / 1000))} s ${d > 0 ? "longer" : "shorter"}`);
  }
  return { differs, agrees };
}

/** Nothing speaks against it, so one press may confirm it with the others like it. */
export const clear = (text: Text, song: Song): boolean => told(text, song).differs.length === 0;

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
