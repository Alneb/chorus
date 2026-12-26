import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "./api/client";
import { arrived, downloadMark } from "./downloadMark.ts";

type Row = Schemas["DownloadDto"];
// eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- a made-up id
const recording = "a" as Row["recording"];
const row = (state: Row["state"], more: Partial<Row> = {}): Row => ({ recording, track: null, state, reason: null, asked_at: 1, from: "ytmusic", ...more });
const now = (step: Schemas["DownloadStepDto"], bytes = 0, total: number | null = null): Schemas["DownloadNowDto"] => ({ recording, step, bytes, total, started_at: 1, elapsed_ms: 1 });

void test("the ring fills with the bytes, and each step says what goes on", () => {
  const at = (n: ReturnType<typeof now>): unknown => downloadMark(row("waiting"), n);
  assert.deepEqual(at(now("resolving")), { kind: "going", share: undefined, says: "Asking YouTube Music…" });
  assert.deepEqual(at(now("fetching", 40, 100)), { kind: "going", share: 0.4, says: "Downloading, 40%" });
  assert.deepEqual(at(now("fetching", 2_000_000)), { kind: "going", share: undefined, says: "Downloading, 2 MB so far" });
  assert.deepEqual(at(now("converting", 10)), { kind: "going", share: undefined, says: "Converting…" });
  assert.deepEqual(at(now("filing")), { kind: "going", share: 1, says: "Adding to the library…" });
  assert.deepEqual(downloadMark(row("filed"), undefined), { kind: "going", share: 1, says: "Adding to the library…" });
});

void test("one that waits, failed or came says so, not that it is on its way for ever", () => {
  assert.deepEqual(downloadMark(row("waiting"), undefined), { kind: "going", share: 0, says: "Waiting its turn" });
  const trouble = { says: "The service refused.", help: "Try again later." };
  assert.deepEqual(downloadMark(row("failed", { trouble }), undefined), { kind: "failed", says: "Couldn’t be downloaded. The service refused. Try again later." });
  const held = downloadMark(row("waiting", { trouble, attempts: 1, next_at: Date.now() + 60_000 }), undefined);
  assert.equal(held?.kind, "held");
  assert.match(held.says, /^Not yet: The service refused\. Try again later\. Next try at \d/);
  assert.equal(downloadMark(row("done"), undefined), undefined);
  // What was said of it last can come after the list does.
  assert.equal(downloadMark(row("done"), now("filing")), undefined);
  assert.equal(downloadMark(undefined, undefined), undefined);
  assert.equal(downloadMark(undefined, undefined, true)?.kind, "going");
});

void test("what came between two readings is known, a second download of a song too", () => {
  const was = [row("done", { finished_at: 5 })];
  assert.deepEqual(arrived(was, was), []);
  assert.equal(arrived([row("filed", { finished_at: 5 })], was).length, 1);
  assert.equal(arrived([], was).length, 1);
  assert.equal(arrived(was, [row("done", { finished_at: 9 })]).length, 1);
});
