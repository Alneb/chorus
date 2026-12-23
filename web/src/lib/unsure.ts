// The songs of a playlist nobody is sure of, by why.
import type { Schemas } from "./api/client";

type SongIs = Schemas["SongIs"];

export type Cause = "guess" | "unsure" | "nowhere" | "nameless" | "gone" | "failed" | "waiting";

/** `row`: what the song's row says; `all`: what to call all of them, after their number. */
export const CAUSES: Record<Cause, { row: string; all: string }> = {
  guess: { row: "The best guess", all: "guessed" },
  unsure: { row: "Several could be it", all: "with several that could be it" },
  nowhere: { row: "No service has it", all: "no service has" },
  nameless: { row: "No title or artist to look for", all: "without a title or artist" },
  gone: { row: "Its file is gone", all: "whose file is gone" },
  failed: { row: "No answer yet, tried again soon", all: "without an answer yet" },
  waiting: { row: "Not looked for yet", all: "not looked for yet" },
};

/** What a person can settle comes first. */
const ORDER: readonly Cause[] = ["guess", "unsure", "nowhere", "nameless", "gone", "failed", "waiting"];

const LOOKED: Partial<Record<Schemas["StreamLookup"], Cause>> = { unsure: "unsure", no_result: "nowhere", no_name: "nameless", failed: "failed" };

/** Why nobody is sure which song this is; `undefined` for one that is known and plays. */
export function causeOf(s: SongIs | undefined): Cause | undefined {
  switch (s?.kind) {
    case "sure": return undefined;
    case "guess": return "guess";
    case "silent": return "gone";
    case "unknown":
    case undefined: return LOOKED[s?.lookup ?? "found"] ?? "waiting";
  }
}

/** How many there are of each cause, those that a person can settle first. */
export function causes(songs: readonly (SongIs | undefined)[]): { cause: Cause; songs: number }[] {
  const all = songs.map(causeOf);
  return ORDER.map((cause) => ({ cause, songs: all.filter((c) => c === cause).length })).filter((c) => c.songs > 0);
}
