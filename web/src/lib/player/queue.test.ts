// Taking songs out of the queue, and back in where they were. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { isLate, restoring } from "./queue.ts";
import type { EntryId, QueueEntry } from "./types.ts";

// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- the caller names the kind
const is = <T>(v: unknown): v is T => v !== undefined;
const e = (n: number): QueueEntry => {
  const made: unknown = { id: n, track: `t${String(n)}` };
  assert.ok(is<QueueEntry>(made));
  return made;
};
const id = (n: number): EntryId => e(n).id;
const all = (...n: number[]): QueueEntry[] => n.map(e);
const without = (some: QueueEntry[], ...n: number[]): QueueEntry[] => some.filter((x) => !n.map(id).includes(x.id));

void test("songs of the list go back beside those still there, runs together", () => {
  const was = { queued: [], following: all(1, 2, 3, 4, 5, 6) };
  const gone = [2, 3, 6].map(id);
  assert.deepEqual(restoring(was, { queued: [], following: without(was.following, 2, 3, 6) }, gone), [
    { op: "fill", tracks: ["t2", "t3"], beside: 4, after: false },
    { op: "fill", tracks: ["t6"], beside: 5, after: true },
  ]);
});

void test("the neighbour that played meanwhile is no place to go back to", () => {
  const was = { queued: [], following: all(1, 2) };
  assert.deepEqual(restoring(was, { queued: [], following: [] }, [id(2)]), [{ op: "append", tracks: ["t2"] }]);
});

void test("what the user queued is as it was; when it moved on, they play next", () => {
  const was = { queued: all(1, 2, 3), following: [] };
  const gone = [id(2)];
  assert.deepEqual(restoring(was, { queued: all(1, 3), following: [] }, gone), [{ op: "clear_user_queue" }, { op: "append", tracks: ["t1", "t2", "t3"] }]);
  assert.deepEqual(restoring(was, { queued: all(3), following: [] }, gone), [{ op: "play_next", tracks: ["t2"] }]);
});

void test("a queue that hasn't the song that plays yet is late, another one is not", () => {
  assert.ok(isLate([], id(1)));
  assert.ok(isLate(all(1, 2), id(3)));
  assert.ok(!isLate(all(1, 2), id(2)));
  assert.ok(!isLate(all(4, 5), id(3)), "a newer list took its place");
  assert.ok(!isLate([], null));
});
