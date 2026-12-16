// The queue as one list of rows of one height: a heading over what the user queued, a heading over
// the list's rest. Where a row lands when it is let go, and the list as it will be. Pure: tested in
// lineup.test.ts.
import type { EntryId, QueueEntry } from "../player/types";

export type Row = { head: "queued" | "following" } | { entry: QueueEntry; queued: boolean };

export function lineUp(queued: readonly QueueEntry[], following: readonly QueueEntry[]): Row[] {
  const part = (head: "queued" | "following", entries: readonly QueueEntry[]): Row[] =>
    entries.length === 0 ? [] : [{ head }, ...entries.map((entry): Row => ({ entry, queued: head === "queued" }))];
  return [...part("queued", queued), ...part("following", following)];
}

export interface Landing {
  /** In the order they had. */
  entries: EntryId[];
  beside: EntryId;
  after: boolean;
  rows: Row[];
}

/**
 * Row `from` was let go at place `to` (as the list looks then), and `held` go with it. They join the
 * part under whose heading they land. `undefined`: nothing changes.
 */
export function land(rows: readonly Row[], from: number, to: number, held: ReadonlySet<EntryId>): Landing | undefined {
  const isHeld = (r: Row | undefined): boolean => r !== undefined && "entry" in r && held.has(r.entry.id);
  if (!isHeld(rows[from])) return undefined;
  // The gap it was let go in, among the rows that stay.
  const others = rows.filter((_, i) => i !== from);
  const gap = others.slice(0, Math.max(1, to)).filter((r) => !isHeld(r)).length;
  const stay = rows.filter((r) => !isHeld(r));
  const up = stay[gap - 1];
  const down = stay[gap];
  const next = up !== undefined && "entry" in up ? { row: up, after: true } : down !== undefined && "entry" in down ? { row: down, after: false } : undefined;
  if (next === undefined) return undefined;
  const moving = rows.flatMap((r) => (isHeld(r) && "entry" in r ? [{ entry: r.entry, queued: next.row.queued }] : []));
  const after = [...stay.slice(0, gap), ...moving, ...stay.slice(gap)];
  const same = after.every((r, i) => {
    const was = rows[i];
    return "entry" in r && was !== undefined && "entry" in was ? r.entry.id === was.entry.id && r.queued === was.queued : was !== undefined && "head" in r && "head" in was && r.head === was.head;
  });
  if (same) return undefined;
  return { entries: moving.map((m) => m.entry.id), beside: next.row.entry.id, after: next.after, rows: tidy(after) };
}

/** A heading with nothing under it goes. */
const tidy = (rows: readonly Row[]): Row[] => rows.filter((r, i) => {
  const below = rows[i + 1];
  return "entry" in r || (below !== undefined && "entry" in below);
});
