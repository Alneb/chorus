// What Tidy up asks, in plain words, and which questions are alike, so one answer can do for all of
// them. The rules only: questions.test.ts.
import type { Schemas } from "./api/client";
import { alike as sameName, SAME_LENGTH_MS } from "./besides.ts";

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
  merge_recordings: { ask: "Are these the same recording?", yes: "Make them one song", no: "Keep them apart" },
  merge_releases: { ask: "Are these the same edition?", yes: "Make them one edition", no: "Keep them apart" },
  group_editions: { ask: "Are these editions of one album?", yes: "Show them as one album", no: "Keep them apart" },
  merge_artists: { ask: "Is this one artist?", yes: "Make them one artist", no: "Keep them apart" },
  match_mb: { ask: "Is your album this one?", yes: "Yes, that’s my album", no: "No, another album" },
  identify_file: { ask: "Is your file this song?", yes: "Write these tags", no: "No, another song" },
};

export const asks = (kind: Schemas["ReviewKind"]): Ask => ASKS[kind] ?? { ask: "Is this right?", yes: "Yes", no: "No" };

/** Why a kind of question comes up at all. */
interface Sort {
  key: string;
  title: string;
  why: string;
}

function said<K extends Schemas["Evidence"]["kind"]>(r: Review, kind: K): EvidenceOf<K> | undefined {
  return r.evidence.find((e): e is EvidenceOf<K> => e.kind === kind);
}

function sortOf(r: Review): Sort {
  if (r.kind === "merge_recordings") {
    if (said(r, "live_album") !== undefined) return { key: "song-live", title: "One is from a live album", why: "It may be a concert or the studio recording: listen to both." };
    const length = said(r, "duration");
    if (length === undefined) return { key: "song-unknown", title: "Same name, but one length isn’t known", why: "Listen to both." };
    if (Math.abs(length.delta_ms) <= SAME_LENGTH_MS) return { key: "song-code", title: "Same name and length, released apart", why: "Usually a reissue, sometimes a new mix." };
    return { key: "song-length", title: "Same name, a few seconds apart", why: "Often just a longer end, sometimes another take." };
  }
  if (r.kind === "merge_artists") {
    if (said(r, "mbid") !== undefined) return { key: "artist-id", title: "Two names, one entry at MusicBrainz", why: "" };
    if (said(r, "text") !== undefined) return { key: "artist-spelling", title: "Only accents, capitals or signs differ", why: "" };
  }
  if (r.kind === "match_mb") {
    const songs = said(r, "tracks");
    return songs !== undefined && songs.of > 0 && songs.agreeing === songs.of
      ? { key: "album-every", title: "Every song fits, but not the name or the rest", why: "" }
      : { key: "album-some", title: "Some songs fit", why: "It may be another edition, or another album." };
  }
  if (r.kind === "identify_file") {
    const by = new Set(r.evidence.flatMap((e) => (e.kind === "claim" ? [e.source] : [])));
    if (by.has("acoustid")) return { key: "file-sound", title: "It sounds like this song", why: "" };
    return by.size > 1
      ? { key: "file-several", title: "Its name and length fit, at more than one place", why: "" }
      : { key: "file-one", title: "Its name and length fit, at one place", why: "" };
  }
  if (r.kind === "merge_releases") return { key: "edition", title: "Files without an album name", why: "chorus put them with the album in the same folder." };
  if (r.kind === "group_editions") return { key: "group", title: "The names agree", why: "" };
  return { key: r.kind, title: "", why: "" };
}

/** What chorus would answer, and why; nothing where a person has to look or listen. */
export interface Advice {
  verdict: Schemas["Verdict"];
  why: string;
}

/** What the answer is read from. */
export interface Asked extends Review {
  sides: readonly { now?: Pick<Schemas["SideFacts"], "title" | "artist" | "count"> | null }[];
  candidates?: readonly Pick<Schemas["ProposalDto"], "title" | "tracks">[];
}

export function advice(r: Asked): Advice | undefined {
  const [a, b] = r.sides.map((s) => s.now ?? undefined);
  if (r.kind === "merge_artists") {
    if (said(r, "mbid") !== undefined) return { verdict: "accept", why: "MusicBrainz has one entry for both." };
    if (a !== undefined && b !== undefined && sameName(a.title, b.title)) return { verdict: "accept", why: "It is one name, written in two ways." };
  }
  if (r.kind === "merge_recordings" && typeof a?.artist === "string" && typeof b?.artist === "string" && !sameName(a.artist, b.artist)) return { verdict: "reject", why: "Others play on one of them." };
  if (r.kind === "group_editions" && a !== undefined && b !== undefined && Math.min(a.count, b.count) === 1 && Math.max(a.count, b.count) > 3) return { verdict: "reject", why: "One is a single song, the other a whole album." };
  if (r.kind === "match_mb") {
    const [songs, theirs] = [said(r, "tracks"), r.candidates?.[0]];
    if (a === undefined || songs === undefined || typeof theirs?.title !== "string" || sameName(a.title, theirs.title)) return undefined;
    const missing = songs.of - songs.agreeing;
    if (missing > 0) return { verdict: "reject", why: `It has another name, and ${String(missing)} of your ${String(songs.of)} songs ${missing === 1 ? "isn’t" : "aren’t"} on it.` };
    if ((theirs.tracks ?? 0) >= songs.of * 2) return { verdict: "reject", why: "It has another name and many more songs: probably a collection." };
  }
  return undefined;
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
  merge_recordings: "Plays, hearts and playlists are added up. Both files stay and the better one plays.",
  merge_releases: "Each song keeps both files and the better one plays.",
  group_editions: "One album with two editions. No song changes.",
  merge_artists: "One page, with the albums and plays of both.",
  match_mb: "Your album takes its dates, label and picture. Your files don’t change.",
  identify_file: "Only the tags your file is missing are filled in. Undo it under Changes.",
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
