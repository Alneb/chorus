// How a download's progress reads (the Downloads page). Pure, so `npm test` covers it.
import { size } from "./format.ts";

/** 0–100 when the whole is known, else `undefined` (an indeterminate bar). */
export function progress(bytes: number, total: number | null | undefined): number | undefined {
  if (total === null || total === undefined || total <= 0) return undefined;
  return Math.min(100, Math.max(0, Math.floor((bytes * 100) / total)));
}

/** "3.2 MB", or "3.2 MB of 4.1 MB". */
export function amount(bytes: number, total: number | null | undefined): string {
  return total === null || total === undefined || total <= 0 ? size(bytes) : `${size(bytes)} of ${size(total)}`;
}

/** "12 s", "2 min 5 s", "1 h 3 min". */
export function elapsed(ms: number): string {
  const seconds = Math.floor(Math.max(0, ms) / 1000);
  if (seconds < 60) return `${String(seconds)} s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${String(minutes)} min ${String(seconds % 60)} s`;
  return `${String(Math.floor(minutes / 60))} h ${String(minutes % 60)} min`;
}
