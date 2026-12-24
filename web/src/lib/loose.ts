// A song that is played from no list of its own: found by a search, in all songs, in the history.
import { offline } from "./offline.svelte";
import { player, type Source } from "./player";
import type { Schemas } from "./api/client";

/** Play the `i`-th of these alone: the server goes on from it as a radio (docs/design/RADIO.md). Away from the
 *  server there is none to be had, so the others follow. */
export function playLoose(ids: readonly Schemas["TrackUid"][], i: number, source: Source = { kind: "tracks" }): void {
  const one = ids[i];
  if (one === undefined) return;
  if (offline.away) player.play(source, [...ids], i);
  else player.play(source, [one]);
}
