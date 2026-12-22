// What Tidy up asks, in plain words, and which questions are alike, so one answer can do for all of
// them. The rules only: questions.test.ts.
import type { Schemas } from "./api/client";

/** What tells one kind of question from another. */
type Review = Pick<Schemas["ReviewDto"], "kind" | "evidence">;
type EvidenceOf<K extends Schemas["Evidence"]["kind"]> = Extract<Schemas["Evidence"], { kind: K }>;

/** A question and its two answers. */
export interface Ask {
  ask: string;
  yes: string;
  no: string;
}

const ASKS: Partial<Record<Schemas["ReviewKind"], Ask>> = {
  merge_recordings: { ask: "Are these the same recording?", yes: "Same song", no: "Different songs" },
  merge_releases: { ask: "Are these the same edition?", yes: "Same edition", no: "Different editions" },
  group_editions: { ask: "Are these editions of one album?", yes: "One album", no: "Two albums" },
  merge_artists: { ask: "Is this one artist?", yes: "One artist", no: "Two artists" },
  match_mb: { ask: "Is your album this one?", yes: "Yes, that’s it", no: "No, it isn’t" },
};

export const asks = (kind: Schemas["ReviewKind"]): Ask => ASKS[kind] ?? { ask: "Is this right?", yes: "Yes", no: "No" };

/** Why a kind of question comes up at all. */
interface Sort {
  key: string;
  title: string;
  why: string;
}

/** Lengths this close are the same to the ear (the server's SAME_LENGTH_MS). */
const SAME_LENGTH_MS = 2000;

function said<K extends Schemas["Evidence"]["kind"]>(r: Review, kind: K): EvidenceOf<K> | undefined {
  return r.evidence.find((e): e is EvidenceOf<K> => e.kind === kind);
}

function sortOf(r: Review): Sort {
  if (r.kind === "merge_recordings") {
    if (said(r, "live_album") !== undefined) return { key: "song-live", title: "One is from a live album", why: "The name fits and the length nearly does, so it may be a concert or the studio recording. Listen to both to tell." };
    const length = said(r, "duration");
    if (length === undefined) return { key: "song-unknown", title: "Same name, but one length isn’t known", why: "Listen to both to tell." };
    if (Math.abs(length.delta_ms) <= SAME_LENGTH_MS) return { key: "song-code", title: "Same name and length, released apart", why: "Each has a release code of its own. That is usually a reissue of the same recording, sometimes a new mix." };
    return { key: "song-length", title: "Same name, a few seconds apart", why: "Often just a longer fade or silence at the end; sometimes another take." };
  }
  if (r.kind === "match_mb") {
    const songs = said(r, "tracks");
    return songs !== undefined && songs.of > 0 && songs.agreeing === songs.of
      ? { key: "album-every", title: "Every song fits, but not the name or the rest", why: "Saying yes gives your album its dates, label and picture." }
      : { key: "album-some", title: "Some songs fit", why: "It may be another edition of your album, or another album." };
  }
  if (r.kind === "merge_releases") return { key: "edition", title: "Files without an album name", why: "chorus put them with the album in the same folder. Saying no takes that back." };
  if (r.kind === "group_editions") return { key: "group", title: "One album or two", why: "The names agree and they share songs." };
  return { key: r.kind, title: asks(r.kind).ask, why: "" };
}

export interface Alike<R> extends Sort {
  items: R[];
}

/** The questions by what they have in common, in the order each kind first comes up. */
export function alike<R extends Review>(items: readonly R[]): Alike<R>[] {
  const groups = new Map<string, Alike<R>>();
  for (const r of items) {
    const sort = sortOf(r);
    const group = groups.get(sort.key);
    if (group === undefined) groups.set(sort.key, { ...sort, items: [r] });
    else group.items.push(r);
  }
  return [...groups.values()];
}

type Kind = Schemas["ReviewKind"];

/** What a yes does, before it is given. */
const DOES: Partial<Record<Kind, string>> = {
  merge_recordings: "They become one song: plays, likes and playlists are added up, both files are kept and the better one plays.",
  merge_releases: "They become one edition: each song keeps both files and the better one plays.",
  group_editions: "They are shown as one album with two editions. No song changes.",
  merge_artists: "They become one artist, with the albums and plays of both.",
  match_mb: "Your album takes its dates, label and picture from that one. Your files don’t change.",
};
export const does = (kind: Kind): string => DOES[kind] ?? "";

/** One thing said of both sides, in words. An empty side: not known. */
export interface Fact {
  name: string;
  sides: [string, string];
}

/** What is known of one side, whether it is ours or a source's record. */
export type Known = Partial<Record<"title" | "artist" | "album" | "version" | "year" | "length" | "songs" | "format" | "from" | "folder" | "code" | "id", string>>;

/** In the order a person tells two things apart by. */
const NAMES: [keyof Known, string][] = [
  ["title", "Name"], ["artist", "Artist"], ["version", "Version"], ["album", "Album"], ["length", "Length"], ["songs", "Songs"],
  ["year", "Year"], ["format", "Format"], ["from", "Source"], ["folder", "Folder"], ["code", "Code"], ["id", "MusicBrainz"],
];

/** What differs and what is equal; what neither side knows is left out. */
export function compare(a: Known, b: Known): { differ: Fact[]; same: string[] } {
  const differ: Fact[] = [];
  const same: string[] = [];
  for (const [key, name] of NAMES) {
    const sides: [string, string] = [a[key] ?? "", b[key] ?? ""];
    if (sides[0] === "" && sides[1] === "") continue;
    if (sides[0] === sides[1]) same.push(name.toLowerCase());
    else differ.push({ name, sides });
  }
  return { differ, same };
}
