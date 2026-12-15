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
