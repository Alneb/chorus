import type { Schemas } from "./api/client";

/** What stands before the other songs: this one was made from them, or they from it. The Android app has the same
 *  words (crates/chorus-domain/src/catalog.rs, `SongTie::said`). */
const SAID: Record<Schemas["SongTie"], readonly [string, string]> = {
  edit_of: ["Edit of", "Edits"],
  remix_of: ["Remix of", "Remixes"],
  instrumental_of: ["Instrumental of", "Instrumentals"],
  a_cappella_of: ["A cappella of", "A cappella"],
  karaoke_of: ["Karaoke of", "Karaoke"],
  samples: ["Samples", "Sampled by"],
  dj_mix_of: ["Mixed from", "In DJ mixes"],
  mashup_of: ["Mashup of", "Mashups"],
};

/** Each kind of link under its name, in the order the server sends them. */
export function byTie<S>(related: readonly (Omit<Schemas["RelatedSong"], "song"> & { song: S })[]): { title: string; songs: S[] }[] {
  const kinds = new Map<string, S[]>();
  for (const { tie, outgoing, song } of related) {
    const title = SAID[tie][outgoing ? 0 : 1];
    const songs = kinds.get(title);
    if (songs === undefined) kinds.set(title, [song]);
    else songs.push(song);
  }
  return [...kinds].map(([title, songs]) => ({ title, songs }));
}
