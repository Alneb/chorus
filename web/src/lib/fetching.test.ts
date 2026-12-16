import assert from "node:assert/strict";
import { test } from "node:test";
import { batchOf, type Row } from "./fetching.ts";

// eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- a test's own ids
const row = (recording: string, state: Row["state"], asked_at: number): Row => ({ recording, state, asked_at }) as unknown as Row;

void test("an album's downloads count from the first one still on the way", () => {
  const rows = [row("old", "done", 1), row("a", "done", 5), row("b", "filed", 5), row("c", "waiting", 5), row("other", "waiting", 5)];
  assert.deepEqual(batchOf(rows, new Set(["old", "a", "b", "c"])), { going: ["b", "c"], done: 1, failed: 0, total: 3 });
});

void test("all in, or some failed", () => {
  assert.deepEqual(batchOf([row("a", "done", 1), row("b", "failed", 2)], new Set(["a", "b"])), { going: [], done: 1, failed: 1, total: 2 });
  assert.deepEqual(batchOf([], new Set(["a"])), { going: [], done: 0, failed: 0, total: 0 });
});
