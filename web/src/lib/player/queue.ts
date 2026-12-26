// The queue's sections, as the terminal client cuts them too (client-core's queue_view.rs).
import type { Schemas } from "../api/client";
import type { EntryId, QueueEntry, Repeat } from "./types";

export interface Sections {
  /** What the user queued by hand. */
  queued: QueueEntry[];
  /** The rest of the list, in play order. */
  following: QueueEntry[];
  /** With repeat on, the list from its start, up to the current song (a shuffled list mixes anew). */
  again: QueueEntry[];
  /** What came before the current song, played or passed over, the last one last. */
  played: QueueEntry[];
  shuffled: boolean;
  repeat: Repeat;
}

export function sections(queue: Schemas["QueueDto"] | undefined): Sections {
  if (queue === undefined) return { queued: [], following: [], again: [], played: [], shuffled: false, repeat: "off" };
  const asked = new Set((queue.state?.user ?? []).map((e) => e.id));
  const at = queue.entries.findIndex((e) => e.id === queue.current);
  const ahead = queue.entries.slice(at + 1);
  const shuffled = (queue.state?.shuffle ?? null) !== null;
  return {
    queued: ahead.filter((e) => asked.has(e.id)),
    following: ahead.filter((e) => !asked.has(e.id)),
    again: queue.repeat === "all" && !shuffled ? queue.entries.slice(0, Math.max(0, at)) : [],
    played: (queue.state?.history ?? []).map((p) => p.entry),
    shuffled,
    repeat: queue.repeat,
  };
}

type Op = Schemas["QueueOp"];

/** The song that plays was put in the queue after everything in this one (entries are numbered upwards). */
export const isLate = (entries: readonly { id: EntryId }[], plays: EntryId | null | undefined): boolean =>
  plays !== null && plays !== undefined && entries.every((e) => e.id < plays);

/** The edits that put entries of the list's rest at the end of what the user queued. */
export function queueing(entries: readonly EntryId[], queued: readonly QueueEntry[]): Op[] {
  const [first, ...rest] = entries.filter((e) => !queued.some((q) => q.id === e));
  if (first === undefined) return [];
  const one: Op = { op: "move", entry: first, before: null };
  return rest.length === 0 ? [one] : [one, { op: "arrange", entries: rest, beside: first, after: true }];
}

/** What is still to come: the user's queue, then the rest of the list. */
type Ahead = Pick<Sections, "queued" | "following">;

/** The edits that put entries taken out of `was` back where they stood, as far as `now` still allows. */
export function restoring(was: Ahead, now: Ahead, gone: readonly EntryId[]): Op[] {
  const ops: Op[] = [];
  const out = new Set(gone);
  const tracks = (some: readonly QueueEntry[]): Schemas["TrackUid"][] => some.map((e) => e.track);
  const mine = was.queued.filter((e) => out.has(e.id));
  if (mine.length > 0) {
    const left = was.queued.filter((e) => !out.has(e.id));
    const same = left.length === now.queued.length && left.every((e, i) => e.id === now.queued[i]?.id);
    // The user's queue has no edit that puts songs in its middle: it is made anew, unless it moved on.
    if (same) ops.push({ op: "clear_user_queue" }, { op: "append", tracks: tracks(was.queued) });
    else ops.push({ op: "play_next", tracks: tracks(mine) });
  }
  const there = new Set(now.following.map((e) => e.id));
  const isOut = (e: QueueEntry | undefined): boolean => e !== undefined && out.has(e.id);
  for (let i = 0; i < was.following.length; i++) {
    const from = i;
    while (isOut(was.following[i])) i++;
    if (i === from) continue;
    const run = tracks(was.following.slice(from, i));
    const next = was.following.slice(i).find((e) => there.has(e.id));
    const before = was.following.slice(0, from).findLast((e) => there.has(e.id));
    if (next !== undefined) ops.push({ op: "fill", tracks: run, beside: next.id, after: false });
    else if (before !== undefined) ops.push({ op: "fill", tracks: run, beside: before.id, after: true });
    else ops.push({ op: "append", tracks: run });
  }
  return ops;
}
