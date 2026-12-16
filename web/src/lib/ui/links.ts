// Where a name leads (owner, 2026-12-14: "clicking a title must always navigate"): a song's title to
// its page, an artist to theirs, an album to its own. Every list, card and player names things through
// these and `To.svelte`, so no place forgets one. `undefined`: nothing to go to (an artist by name only).
import type { Schemas } from "../api/client";
import type { Route } from "../router.svelte";

type Id<K extends keyof Schemas> = Schemas[K] | null | undefined;

export const songTo = (recording: Id<"RecordingUid">): Route | undefined => (recording === null || recording === undefined ? undefined : { page: "song", id: recording });
export const artistTo = (artist: Id<"ArtistUid">): Route | undefined => (artist === null || artist === undefined ? undefined : { page: "artist", id: artist });
export const albumTo = (release: Id<"ReleaseUid">): Route | undefined => (release === null || release === undefined ? undefined : { page: "album", id: release });

/** A click that a link inside a row already answers: the row must not also play or pick. A finger means
 *  the row (owner, 2026-12-15: a tap on a phone plays); the pages are in the row's menu. */
export function onLink(e: Event): boolean {
  if (!(e.target instanceof Element) || e.target.closest("a[href]") === null) return false;
  if (!window.matchMedia("(pointer: coarse)").matches) return true;
  e.preventDefault();
  return false;
}
