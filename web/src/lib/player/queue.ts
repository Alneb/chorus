// The queue's sections, as the terminal client cuts them too (client-core's queue_view.rs).
import type { Schemas } from "../api/client";
import type { QueueEntry, Repeat } from "./types";

export interface Sections {
  /** What the user queued by hand. */
  queued: QueueEntry[];
  /** The rest of the list, in play order. */
  following: QueueEntry[];
  /** What played before the current song, the last one last. */
  played: QueueEntry[];
  shuffled: boolean;
  repeat: Repeat;
}

export function sections(queue: Schemas["QueueDto"] | undefined): Sections {
  if (queue === undefined) return { queued: [], following: [], played: [], shuffled: false, repeat: "off" };
  const asked = new Set((queue.state?.user ?? []).map((e) => e.id));
  const ahead = queue.entries.slice(queue.entries.findIndex((e) => e.id === queue.current) + 1);
  return {
    queued: ahead.filter((e) => asked.has(e.id)),
    following: ahead.filter((e) => !asked.has(e.id)),
    played: (queue.state?.history ?? []).map((p) => p.entry),
    shuffled: (queue.state?.shuffle ?? null) !== null,
    repeat: queue.repeat,
  };
}
