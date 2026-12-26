// A move made on a queue that has changed since: where the person meant it to go, in the queue as it is now
// (docs/design/RADIO.md, "What a person placed stays"). The core does the same (client-core's queue_sync/aim.rs).
import type { Schemas } from "../api/client";
import type { EntryId, QueueEntry } from "./types";

type Op = Schemas["QueueOp"];
type Queue = Pick<Schemas["QueueDto"], "entries" | "current" | "state">;

/** Said when a song that was let go has no place any more. */
export const NO_PLACE = "The queue changed meanwhile, so the song couldn’t be moved.";

export interface Move {
  /** In the order they are to have. */
  entries: readonly EntryId[];
  beside: EntryId;
  after: boolean;
  /** The list as the person left it, the moved ones in their new place. */
  seen: readonly QueueEntry[];
}

export interface Aimed {
  /** Puts songs in again that were taken out meanwhile: a radio may have chosen others while they were held. */
  bring?: Op;
  put?: Op;
}

/** The edits that make `move` fit `now`; none when there is nothing left to do, or nothing to put it beside. */
export function aim(now: Queue, move: Move): Aimed {
  const next = now.entries.findIndex((e) => e.id === now.current) + 1;
  const toCome = new Set(now.entries.slice(next).map((e) => e.id));
  const played = new Set([...now.entries.slice(0, next), ...(now.state?.history ?? []).map((p) => p.entry)].map((e) => e.id));
  const queued = new Set((now.state?.user ?? []).map((e) => e.id));
  const playing = now.state?.now?.layer === "context" ? now.current : undefined;
  const fits = toCome.has(move.beside) || (move.after && move.beside === playing);
  const place = fits ? { beside: move.beside, after: move.after } : near(move, toCome);
  if (place === undefined) return {};
  const here = move.entries.filter((e) => toCome.has(e));
  const lost = move.seen.filter((e) => move.entries.includes(e.id) && !toCome.has(e.id) && !played.has(e.id)).map((e) => e.track);
  // No edit puts new songs into the middle of the user's own queue.
  const bring: Op = queued.has(place.beside) ? { op: "append", tracks: lost } : { op: "fill", tracks: lost, ...place };
  const put: Op = { op: "arrange", entries: here, ...place };
  return { ...(lost.length > 0 ? { bring } : {}), ...(here.length > 0 ? { put } : {}) };
}

/** The nearest entry around the moved ones that is still to come, on the side they were put by if there is one. */
function near({ entries, after, seen }: Move, toCome: ReadonlySet<EntryId>): { beside: EntryId; after: boolean } | undefined {
  const at = seen.findIndex((e) => entries.includes(e.id));
  if (at < 0) return undefined;
  const there = (e: QueueEntry): boolean => !entries.includes(e.id) && toCome.has(e.id);
  const above = seen.slice(0, at).findLast(there);
  const below = seen.slice(at).find(there);
  const [by, behind] = after ? [above ?? below, above !== undefined] : [below ?? above, below === undefined];
  return by === undefined ? undefined : { beside: by.id, after: behind };
}
