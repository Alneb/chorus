// What the mark of one song says of its way into the library: every place that shows one asks here, so the player,
// a list and an album never tell different things. Pure, so `npm test` covers it.
import type { Schemas } from "./api/client";
import { amount, progress } from "./downloadProgress.ts";
import { provider } from "./format.ts";

type Row = Pick<Schemas["DownloadDto"], "state" | "from" | "trouble" | "reason" | "next_at" | "attempts">;
type Now = Schemas["DownloadNowDto"];

/** `going`: `share` is 0 to 1, left out while nobody can tell. `held`: it is tried again by itself. */
export type DownloadMark =
  | { readonly kind: "going"; readonly share: number | undefined; readonly says: string }
  | { readonly kind: "held" | "failed"; readonly says: string };

/** What the server does with the song it is at. */
export function stepSays(now: Pick<Now, "step" | "bytes" | "total">, from: Row["from"]): string {
  switch (now.step) {
    case "resolving":
      return `Asking ${from === null || from === undefined ? "the service" : provider(from)}…`;
    case "fetching": {
      const share = progress(now.bytes, now.total);
      return share === undefined ? `Downloading, ${amount(now.bytes, undefined)} so far` : `Downloading, ${String(share)}%`;
    }
    case "converting":
      return "Converting…";
    case "filing":
      return "Adding to the library…";
  }
}

const why = (row: Row): string => (row.trouble ? `${row.trouble.says} ${row.trouble.help}`.trim() : (row.reason ?? ""));

/** `row`: the song on the server's list; `now`: what the server does, when it is at this song; `asked`: a press it
    hasn't answered yet. `undefined`: nothing is on the way. */
export function downloadMark(row: Row | undefined, now: Now | undefined, asked = false): DownloadMark | undefined {
  if (row?.state === "filed") return { kind: "going", share: 1, says: "Adding to the library…" };
  if (now !== undefined && row?.state !== "done" && row?.state !== "failed") {
    const share = now.step === "filing" ? 1 : now.step === "fetching" ? progress(now.bytes, now.total) : undefined;
    return { kind: "going", share: share === undefined ? undefined : share / (now.step === "filing" ? 1 : 100), says: stepSays(now, row?.from) };
  }
  if (asked) return { kind: "going", share: undefined, says: "Asking the server…" };
  if (row?.state === "failed") return { kind: "failed", says: `Couldn’t be downloaded. ${why(row)}`.trim() };
  if (row?.state !== "waiting") return undefined;
  const reason = why(row);
  if (reason === "") return { kind: "going", share: 0, says: "Waiting its turn" };
  const next = typeof row.next_at === "number" ? ` Next try at ${new Date(row.next_at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}.` : "";
  return { kind: "held", says: `Not yet: ${reason}${next}` };
}

/** The songs whose file came between two readings of the list: new on it as done, or done again. */
export function arrived(before: readonly Schemas["DownloadDto"][], after: readonly Schemas["DownloadDto"][]): Schemas["DownloadDto"][] {
  const ended = new Map(before.filter((r) => r.state === "done").map((r) => [r.recording, r.finished_at]));
  return after.filter((r) => r.state === "done" && (!ended.has(r.recording) || ended.get(r.recording) !== r.finished_at));
}
