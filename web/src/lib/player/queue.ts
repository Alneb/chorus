// The queue's sections, as the terminal client cuts them too (client-core's queue_view.rs).
import type { Schemas } from "../api/client";
import type { QueueEntry } from "./types";

export interface Sections {
  /** What the user queued by hand. */
  queued: QueueEntry[];
  /** The rest of the list, in play order. */
  following: QueueEntry[];
}

export function sections(queue: Schemas["QueueDto"] | undefined): Sections {
  if (queue === undefined) return { queued: [], following: [] };
  const asked = new Set((queue.state?.user ?? []).map((e) => e.id));
  const ahead = queue.entries.slice(queue.entries.findIndex((e) => e.id === queue.current) + 1);
  return { queued: ahead.filter((e) => asked.has(e.id)), following: ahead.filter((e) => !asked.has(e.id)) };
}
