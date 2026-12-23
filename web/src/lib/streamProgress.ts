// What the player says while a song loads. Pure, so `npm test` covers the wording.
import type { Schemas } from "./api/client";
import { amount, progress } from "./downloadProgress.ts";

type Activity = Pick<Schemas["StreamActivityDto"], "phase" | "bytes" | "total" | "reason">;

export interface StreamLineInput {
  activity?: Activity | undefined;
  playing: boolean;
  waiting: boolean;
  streamed: boolean;
  provider?: string | undefined;
  buffered?: number | undefined;
}

/** The waiting words: the provider lookup, the bytes (with their share), buffering, or why it failed. */
export function streamLine({ activity, playing, waiting, streamed, provider, buffered }: StreamLineInput): string | undefined {
  // It sounds: whatever failed before was tried again and is no longer news.
  if (playing && !waiting) return undefined;
  if (activity?.phase === "failed") {
    return activity.reason !== null && activity.reason !== undefined ? `Couldn’t play: ${activity.reason}` : "Couldn’t play.";
  }
  if (!waiting) return undefined;
  const name = provider ?? "the service";
  if (activity?.phase === "resolving") return `Asking ${name} where the audio is…`;
  if (activity?.phase === "fetching") {
    const share = progress(activity.bytes, activity.total);
    const got = activity.bytes > 0 ? `Fetching ${amount(activity.bytes, activity.total)}` : `Fetching from ${name}`;
    return `${got}${share !== undefined ? ` (${String(share)}%)` : ""}…`;
  }
  // All of it is here: only the sound still has to begin.
  if (buffered !== undefined && buffered >= 99.5) return "Starting…";
  if (buffered !== undefined) return `Buffering ${String(Math.round(buffered))}%`;
  return streamed ? `Asking ${name} where the audio is…` : "Buffering…";
}
