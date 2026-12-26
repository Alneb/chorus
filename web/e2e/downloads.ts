// A made-up list of downloads: the test's server asks no service, so nothing is ever downloaded there.
import type { Page } from "playwright";

export interface Row { recording: string; state: "waiting" | "filed" | "done" | "failed"; [more: string]: unknown }

/** Two songs or more of the library, as the server lists them. */
export type Known = { recording: string } & Record<string, unknown>;

export function row(track: Known, state: Row["state"], more: Record<string, unknown> = {}): Row {
  return { recording: track.recording, track, state, reason: null, asked_at: Date.now() - 60_000, from: "ytmusic", attempts: 0, ...more };
}

/** Every kind of row there is: one that waits, one filed, one failed, one alone that came and an album that did. */
export function everyKind(tracks: readonly Known[]): Row[] {
  const [a, b, c, d, ...rest] = tracks;
  if (a === undefined || b === undefined || c === undefined || d === undefined) throw new Error("the library has too few songs");
  const came = { finished_at: Date.now(), size: 3_000_000, format: "original", path: "YTMusic/Somebody/Something/01 A song.opus" };
  const trouble = { says: "The service refused.", help: "Try again later.", kind: "refused" };
  return [
    row(a, "waiting"), row(b, "filed"), row(c, "failed", { reason: "refused", trouble, attempts: 4, finished_at: Date.now() }), row(d, "done", came),
    ...rest.map((t) => row(t, "done", came)),
  ];
}

/** Answers `/api/downloads` with what `rows` says at that moment. */
export async function listed(page: Page, rows: () => readonly Row[]): Promise<void> {
  // Reads asked for together go as one request, where this answer couldn't be given: each goes alone here.
  await page.route(/\/api\/batch$/, (route) => route.fulfill({ status: 405 }));
  await page.route(/\/api\/downloads$/, async (route) => {
    if (route.request().method() === "GET") await route.fulfill({ json: { items: rows(), read_only: false, now: null, pause: null, each_ms: 5000, free_bytes: 1e10 } });
    else await route.fallback();
  });
}
