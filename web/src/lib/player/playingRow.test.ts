import assert from "node:assert/strict";
import { test } from "node:test";
import { playingRows } from "./playingRow.ts";

const list = [1, 2, 3, 2, 4].map((id) => ({ id }));
const rows = (now?: number, before?: number, after?: number): number[] => [...playingRows(list, now, before, after)];

void test("a song that stands twice is marked where it plays", () => {
  assert.deepEqual(rows(2, 1, 3), [1]);
  assert.deepEqual(rows(2, 3, 4), [3]);
  assert.deepEqual(rows(2, undefined, 4), [3], "started right there");
  assert.deepEqual(rows(2, 9, 9), [1, 3], "shuffled: nothing tells them apart");
});

void test("a song that stands once, or not at all", () => {
  assert.deepEqual(rows(3), [2]);
  assert.deepEqual(rows(7), []);
  assert.deepEqual(rows(), []);
});
