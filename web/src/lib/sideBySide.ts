// An edition's songs beside those of the sources' records of it, track by track (METADATA.md §11).
import type { Schemas } from "./api/client";
import { alike, SAME_LENGTH_MS } from "./besides.ts";

export interface Song {
  title: string;
  length: number | null;
}
/** One place on the album: what is here, then what each record has there. */
export interface Line {
  disc: number;
  position: number;
  songs: (Song | undefined)[];
}

type Placed = Song & { disc: number; position: number };

export const here = (media: readonly Schemas["MediumDto"][]): Placed[] =>
  media.flatMap((m) => m.tracks.map((t, i) => ({ disc: m.position, position: t.position ?? i + 1, title: t.title, length: t.duration_ms ?? null })));

/** A source that doesn't say the disc begins again at 1 with each. */
export function there(tracks: readonly Schemas["FactsDto"][]): Placed[] {
  let disc = 1;
  let last = 0;
  return tracks.map((t) => {
    const position = t.track_position ?? last + 1;
    if (typeof t.disc === "number") disc = t.disc;
    else if (position <= last) disc++;
    last = position;
    return { disc, position, title: t.title ?? "", length: t.length_ms ?? null };
  });
}

export function lines(lists: readonly (readonly Placed[])[]): Line[] {
  const all = new Map<string, Line>();
  for (const [i, list] of lists.entries()) {
    for (const { disc, position, title, length } of list) {
      const key = `${String(disc)} ${String(position)}`;
      const line = all.get(key) ?? { disc, position, songs: lists.map(() => undefined) };
      line.songs[i] = { title, length };
      all.set(key, line);
    }
  }
  return [...all.values()].sort((a, b) => a.disc - b.disc || a.position - b.position);
}

/** How a record's song isn't the one that is here; both `false`: they agree. */
export function apart(ours: Song | undefined, theirs: Song | undefined): { title: boolean; length: boolean } {
  if (ours === undefined || theirs === undefined) return { title: ours !== theirs, length: false };
  return {
    title: !alike(ours.title, theirs.title),
    length: ours.length !== null && theirs.length !== null && Math.abs(ours.length - theirs.length) > SAME_LENGTH_MS,
  };
}
