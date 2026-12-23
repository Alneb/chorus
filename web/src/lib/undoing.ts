// What an undo has to put back. Pure, so `npm test` covers it.

/** "Love these": those to change and to which side; an undo changes only them, so what was loved before
    stays loved. All loved already: none of them any more. */
export function turned<T>(all: readonly T[], isOn: (t: T) => boolean): { on: boolean; changed: T[] } {
  const on = !all.every(isOn);
  return { on, changed: all.filter((t) => isOn(t) !== on) };
}

/** Ctrl+Z, or Cmd+Z; with Shift it is a redo, and in a field it is the field's own. */
export function isUndoKey(e: Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "shiftKey" | "altKey" | "key">, typing: boolean): boolean {
  return (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && !typing && e.key.toLowerCase() === "z";
}
