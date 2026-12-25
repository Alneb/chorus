// Who took part in an album or a song, as Discogs says: each person once, with everything they did.
import type { Schemas } from "./api/client";

type Person = Schemas["PersonDto"];

export interface Taker {
  name: string;
  artist: Schemas["ArtistUid"] | null;
  /** "electric guitar", "producer". */
  did: string[];
  /** On so many songs of the album; `undefined`: on all of it. */
  songs: number | undefined;
}

const ROLES: Partial<Record<Person["role"], string>> = { dj_mixer: "DJ mix", performer: "" };

/** What was done, in words. Discogs' own word is enough for who played something. */
export function deed(p: Person): string {
  const role = ROLES[p.role] ?? p.role.replaceAll("_", " ");
  const what = p.what ?? "";
  if (role === "") return what === "" ? "performer" : what.toLowerCase();
  return what === "" ? role : `${role} (${what.toLowerCase()})`;
}

/** Who made the music first, then who recorded it. */
const LATER: readonly Person["role"][] = ["producer", "engineer", "mixer", "mastering", "compiler", "other"];

/** The people of an album, or of one song of it: what is said of the whole album is said of the song too. */
export function takers(said: Schemas["AlbumPeopleDto"], song?: Schemas["RecordingUid"]): Taker[] {
  const all = new Map<string, Taker & { on: Set<string> | undefined; later: boolean }>();
  const add = (p: Person, on: string | undefined): void => {
    const name = p.credited_as ?? p.name;
    const later = LATER.includes(p.role);
    const known = all.get(p.name) ?? { name, artist: p.artist ?? null, did: [], songs: undefined, on: new Set<string>(), later };
    const did = deed(p);
    if (!known.did.includes(did)) known.did.push(did);
    if (on === undefined) known.on = undefined;
    else known.on?.add(on);
    known.later &&= later;
    all.set(p.name, known);
  };
  for (const s of said.songs) if (song === undefined || s.recording === song) for (const p of s.people) add(p, song === undefined ? s.recording : undefined);
  for (const p of said.album) add(p, undefined);
  return [...all.values()]
    .sort((a, b) => Number(a.later) - Number(b.later) || Number(a.on !== undefined) - Number(b.on !== undefined))
    .map(({ name, artist, did, on }) => ({ name, artist, did, songs: on?.size }));
}
