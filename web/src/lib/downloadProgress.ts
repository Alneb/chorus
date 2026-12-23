// How a download's progress reads (the Downloads page). Pure, so `npm test` covers it.
import type { Schemas } from "./api/client";
import { size } from "./format.ts";

type Row = Schemas["DownloadDto"];

/** Songs of one album that stand together in a list. */
export interface Group { key: string; rows: Row[]; /** Of the album's songs on the whole list, those that came. */ came: number; asked: number }

const albumOf = (d: Row): string | undefined => d.track?.album_id;

/** `rows` with an album's songs together, at the place of its first; `all`: the whole list, to say "7 of 10". */
export function grouped(rows: readonly Row[], all: readonly Row[]): Group[] {
  const groups = new Map<string, Group>();
  for (const d of rows) {
    const key = albumOf(d) ?? d.recording;
    const group = groups.get(key) ?? { key, rows: [], came: 0, asked: 0 };
    group.rows.push(d);
    groups.set(key, group);
  }
  for (const d of all) {
    const group = groups.get(albumOf(d) ?? d.recording);
    if (group === undefined) continue;
    group.asked++;
    if (d.state === "done" || d.state === "filed") group.came++;
  }
  return [...groups.values()];
}

/** The list in its parts; the song being fetched `now` stands apart. `cancellable`: what isn't being filed yet;
    `retriable`: failed songs that are still known. */
export function parts(all: readonly Row[], now: Row["recording"] | undefined): { queue: Row[]; cancellable: Row[]; failed: Row[]; retriable: Row[]; done: Row[] } {
  const queue = all.filter((d) => (d.state === "waiting" && d.recording !== now) || d.state === "filed");
  const failed = all.filter((d) => d.state === "failed");
  return {
    queue,
    cancellable: queue.filter((d) => d.state === "waiting"),
    failed,
    retriable: failed.filter((d) => d.track !== null && d.track !== undefined),
    done: all.filter((d) => d.state === "done"),
  };
}

/** "about 12 min" for `waiting` songs of `each` ms, or nothing when it can't be said honestly. */
export function left(waiting: number, each: number | null | undefined, held: boolean): string | undefined {
  if (held || waiting === 0 || each === null || each === undefined || each <= 0) return undefined;
  const minutes = Math.ceil((waiting * each) / 60_000);
  if (minutes < 60) return `about ${String(minutes)} min`;
  return `about ${String(Math.round(minutes / 60))} h`;
}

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
