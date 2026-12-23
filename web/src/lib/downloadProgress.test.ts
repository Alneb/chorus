import assert from "node:assert/strict";
import { test } from "node:test";
import { amount, elapsed, parts, progress } from "./downloadProgress.ts";

void test("progress is a whole percentage, or nothing without a known whole", () => {
  assert.equal(progress(0, 100), 0);
  assert.equal(progress(25, 100), 25);
  assert.equal(progress(999, 100), 100);
  assert.equal(progress(5, 0), undefined);
  assert.equal(progress(5, null), undefined);
});

void test("bytes read as part of a whole when there is one", () => {
  assert.equal(amount(500, undefined), "500 bytes");
  assert.equal(amount(500, 0), "500 bytes");
  assert.equal(amount(500, 2000), "500 bytes of 2 KB");
});

void test("elapsed reads in seconds, minutes and hours", () => {
  assert.equal(elapsed(0), "0 s");
  assert.equal(elapsed(12_900), "12 s");
  assert.equal(elapsed(125_000), "2 min 5 s");
  assert.equal(elapsed(3_780_000), "1 h 3 min");
});

void test("the list in its parts: what can be cancelled isn't being filed, what can be tried again is still known", () => {
  type Row = Parameters<typeof parts>[0][number];
  // eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- only what `parts` looks at
  const row = (recording: string, state: Row["state"], track: object | null = {}): Row => ({ recording, state, track }) as unknown as Row;
  const all = [row("now", "waiting"), row("a", "waiting"), row("b", "filed"), row("c", "failed"), row("gone", "failed", null), row("d", "done")];
  const p = parts(all, all[0]?.recording);
  const names = (rows: readonly Row[]): string[] => rows.map((r) => String(r.recording));
  assert.deepEqual(names(p.queue), ["a", "b"]);
  assert.deepEqual(names(p.cancellable), ["a"]);
  assert.deepEqual(names(p.failed), ["c", "gone"]);
  assert.deepEqual(names(p.retriable), ["c"]);
  assert.deepEqual(names(p.done), ["d"]);
  assert.deepEqual(names(parts(all, undefined).queue), ["now", "a", "b"]);
});
