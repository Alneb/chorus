// This browser's kept choices: one JSON object per key in localStorage. Nothing breaks without it
// (a private window, blocked storage): the choices then last until the page closes.

/** Where the last searches are (ui/searched.svelte.ts). */
export const SEARCHED = "chorus.searched";
/** The year of birth, for those who compare it with their listening age (pages/Wrapped.svelte). */
export const BORN = "chorus.born";

/** The object kept under `key`, or an empty one. */
export function readStored(key: string): Partial<Record<string, unknown>> {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(key) ?? "{}");
    return typeof v === "object" && v !== null ? { ...v } : {};
  } catch {
    return {};
  }
}

/** Keep `value` under `key`, quietly when the browser refuses. */
export function writeStored(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Kept in memory only.
  }
}
