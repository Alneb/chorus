// Picking rows of a list as file managers and foobar2000 do: a click picks one, Ctrl (⌘) adds or takes
// one away, Shift picks everything from the last plain or Ctrl click. Pure: tested in selection.test.ts.

export interface Selection {
  readonly picked: ReadonlySet<number>;
  /** Where a Shift click or Shift+arrow counts from. */
  readonly anchor: number | undefined;
}

export const NONE: Selection = { picked: new Set(), anchor: undefined };

export interface Mods {
  shift: boolean;
  /** Ctrl, or ⌘ on a Mac. */
  toggle: boolean;
}

function range(a: number, b: number): number[] {
  const [lo, hi] = a <= b ? [a, b] : [b, a];
  return Array.from({ length: hi - lo + 1 }, (_, k) => lo + k);
}

/** The selection after clicking row `i`. */
export function pick(s: Selection, i: number, mods: Mods): Selection {
  if (mods.shift && s.anchor !== undefined) {
    const span = range(s.anchor, i);
    return { picked: new Set(mods.toggle ? [...s.picked, ...span] : span), anchor: s.anchor };
  }
  if (mods.toggle) {
    const next = new Set(s.picked);
    if (next.has(i)) next.delete(i);
    else next.add(i);
    return { picked: next, anchor: i };
  }
  return { picked: new Set([i]), anchor: i };
}

export const all = (length: number): Selection => ({ picked: new Set(Array.from({ length }, (_, k) => k)), anchor: 0 });

/** What a menu on row `i` acts on: the whole selection when the row is in it, else that row alone. */
export function target(s: Selection, i: number): { rows: number[]; selection: Selection } {
  if (s.picked.has(i) && s.picked.size > 1) return { rows: [...s.picked].toSorted((a, b) => a - b), selection: s };
  return { rows: [i], selection: { picked: new Set([i]), anchor: i } };
}

/** Rows past the end are gone (the list got shorter). */
export function within(s: Selection, length: number): Selection {
  const picked = [...s.picked].filter((i) => i < length);
  if (picked.length === s.picked.size) return s;
  return { picked: new Set(picked), anchor: s.anchor !== undefined && s.anchor < length ? s.anchor : undefined };
}

/** Where `rows` are once they went before row `to`, and whether that changes anything. */
export function movedTo(rows: readonly number[], to: number): { at: number; same: boolean } {
  const at = to - rows.filter((i) => i < to).length;
  return { at, same: rows.toSorted((a, b) => a - b).every((i, k) => i === at + k) };
}
