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
  /** What played before the current song, the last one last. */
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

/** The edits that put entries of the list's rest at the end of what the user queued. */
export function queueing(entries: readonly EntryId[], queued: readonly QueueEntry[]): Op[] {
  const [first, ...rest] = entries.filter((e) => !queued.some((q) => q.id === e));
  if (first === undefined) return [];
  const one: Op = { op: "move", entry: first, before: null };
  return rest.length === 0 ? [one] : [one, { op: "arrange", entries: rest, beside: first, after: true }];
}
