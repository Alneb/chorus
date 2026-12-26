// "Never play Burial again" is two changes in the journal: never suggested, and out of shuffles. The list shows
// them as the one thing that was asked for. Pure, so `npm test` covers it.

interface Change {
  at: number;
  mark?: { mark: string; scope?: string; on?: boolean; target?: { kind: string; id: string } } | null;
  undoes?: string | null;
  undone_by?: string | null;
}

/** A change, and the other half of it when it was made as two. */
export interface Row<E> {
  event: E;
  twin?: E;
}

const TOGETHER_MS = 10_000;

function halves(a: Change, b: Change): boolean {
  const [x, y] = [a.mark, b.mark];
  if (x?.mark !== "exclusion" || y?.mark !== "exclusion") return false;
  const same = x.on === y.on && x.scope !== y.scope && x.target?.kind === "artist" && y.target?.kind === "artist" && x.target.id === y.target.id;
  // One half taken back alone: both are shown, so the other can be too.
  const alike = ((a.undone_by ?? null) === null) === ((b.undone_by ?? null) === null) && ((a.undoes ?? null) === null) === ((b.undoes ?? null) === null);
  return same && alike && Math.abs(a.at - b.at) <= TOGETHER_MS;
}

/** The rows of a list of changes, newest first. */
export function joined<E extends Change>(events: readonly E[]): Row<E>[] {
  const out: Row<E>[] = [];
  for (let i = 0; i < events.length; i++) {
    const [event, next] = [events[i], events[i + 1]];
    if (event === undefined) break;
    if (next !== undefined && halves(event, next)) {
      out.push({ event, twin: next });
      i++;
    } else out.push({ event });
  }
  return out;
}
