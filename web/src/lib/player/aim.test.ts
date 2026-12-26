// A song let go in a queue that changed while it was held (owner, 2026-12-26). `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { aim } from "./aim.ts";
import type { EntryId, QueueEntry } from "./types.ts";

// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- the caller names the kind
const is = <T>(v: unknown): v is T => v !== undefined;
const e = (n: number): QueueEntry => {
  const made: unknown = { id: n, track: `t${String(n)}` };
  assert.ok(is<QueueEntry>(made));
  return made;
};
const id = (n: number): EntryId => e(n).id;
type Queue = Parameters<typeof aim>[0];
/** A list that plays `on`, with `user` queued by hand. */
const queue = (on: number, all: number[], user: number[] = []): Queue => {
  const made: unknown = { entries: all.map(e), current: on, state: { now: { layer: "context", slot: 0 }, user: user.map(e), history: [] } };
  assert.ok(is<Queue>(made));
  return made;
};
// 6 was put behind 3, while 1 played.
const move = { entries: [id(6)], beside: id(3), after: true, seen: [2, 3, 6, 4, 5].map(e) };

void test("where nothing changed it goes where it was put", () => {
  assert.deepEqual(aim(queue(1, [1, 2, 3, 4, 5, 6]), move), { put: { op: "arrange", entries: [6], beside: 3, after: true } });
});

void test("the song it was put beside is gone: the nearest one left takes its part", () => {
  assert.deepEqual(aim(queue(1, [1, 2, 4, 5, 6]), move).put, { op: "arrange", entries: [6], beside: 2, after: true });
  assert.deepEqual(aim(queue(1, [1, 4, 5, 6]), move).put, { op: "arrange", entries: [6], beside: 4, after: false });
});

void test("songs were taken from the front meanwhile", () => {
  assert.deepEqual(aim(queue(3, [1, 2, 3, 4, 5, 6]), move).put, { op: "arrange", entries: [6], beside: 3, after: true });
  assert.deepEqual(aim(queue(4, [1, 2, 3, 4, 5, 6]), move).put, { op: "arrange", entries: [6], beside: 5, after: false });
});

void test("the moved song itself was replaced: it comes in again", () => {
  assert.deepEqual(aim(queue(1, [1, 2, 3, 4, 9]), move), { bring: { op: "fill", tracks: ["t6"], beside: 3, after: true } });
  assert.deepEqual(aim(queue(1, [1, 3, 4], [3]), move), { bring: { op: "append", tracks: ["t6"] } });
});

void test("one that plays by now stays, and in another list there is no place", () => {
  assert.deepEqual(aim(queue(6, [1, 6, 2, 3, 4]), move), {});
  assert.deepEqual(aim(queue(20, [20, 21]), move), {});
});
