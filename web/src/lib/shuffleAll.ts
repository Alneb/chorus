// "Shuffle everything": all songs of the part of the library the lists show (where.svelte.ts).
import type { Schemas } from "./api/client";
import { everyFile, everything } from "./data";
import { notices } from "./notices.svelte";
import { offline, offlineSongs } from "./offline.svelte";
import { player } from "./player";
import { begun } from "./player/latest";
import type { Where } from "./prefs.svelte";
import { whereNow } from "./where.svelte";

type TrackId = Schemas["TrackUid"];

export const SHUFFLES: Record<Where, string> = {
  all: "Shuffle everything",
  server: "Shuffle what is on the server",
  device: "Shuffle what is on this device",
};
const NOTHING: Record<Where, string> = {
  all: "There is nothing to shuffle yet. Something new plays without it.",
  server: "No song is on the server as a file.",
  device: "Nothing is on this device yet.",
};

const mixed = <T>(of: readonly T[]): T[] => of.map((v) => ({ v, at: Math.random() })).toSorted((a, b) => a.at - b.at).map(({ v }) => v);

export async function shuffleAll(): Promise<void> {
  const [still, where] = [begun(), whereNow()];
  const here = async (): Promise<TrackId[]> => (await offlineSongs(offline.view?.here ?? [])).map((t) => t.id);
  // Only of the whole library can the server deal the songs that follow.
  const { from, tracks } =
    where === "all" ? await everything() : { from: { kind: "library" } as const, tracks: mixed(where === "server" ? await everyFile() : await here()) };
  if (tracks.length === 0) notices.say(NOTHING[where]);
  else if (still()) player.play(from, tracks);
}
