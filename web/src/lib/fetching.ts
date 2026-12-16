// How far the download of one album or playlist is, out of the server's whole list.
import type { Schemas } from "./api/client";

export type Row = Pick<Schemas["DownloadDto"], "recording" | "state" | "asked_at">;

export interface Batch {
  /** Those still to come. */
  going: Schemas["RecordingUid"][];
  done: number;
  failed: number;
  total: number;
}

/** These songs' downloads: while some are on the way, only those asked for since the first of them. */
export function batchOf(rows: readonly Row[], songs: ReadonlySet<string>): Batch {
  const mine = rows.filter((r) => songs.has(r.recording));
  const on = mine.filter((r) => r.state === "waiting" || r.state === "filed");
  const since = on.length === 0 ? 0 : Math.min(...on.map((r) => r.asked_at));
  const these = mine.filter((r) => r.asked_at >= since);
  return {
    going: on.map((r) => r.recording),
    done: these.filter((r) => r.state === "done").length,
    failed: these.filter((r) => r.state === "failed").length,
    total: these.length,
  };
}
