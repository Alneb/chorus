// Selecting rows: click, Ctrl click, Shift click, select all. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { all, movedTo, NONE, pick, target, within } from "./selection.ts";

const plain = { shift: false, toggle: false };
const ctrl = { shift: false, toggle: true };
const shift = { shift: true, toggle: false };
const rows = (s: { picked: ReadonlySet<number> }): number[] => [...s.picked].toSorted((a, b) => a - b);

void test("a click picks one row", () => {
  assert.deepEqual(rows(pick(pick(NONE, 3, plain), 5, plain)), [5]);
});

void test("Ctrl adds and takes away", () => {
  const s = pick(pick(pick(NONE, 1, plain), 4, ctrl), 1, ctrl);
  assert.deepEqual(rows(s), [4]);
});

void test("Shift picks from the anchor, either way", () => {
  assert.deepEqual(rows(pick(pick(NONE, 5, plain), 2, shift)), [2, 3, 4, 5]);
  assert.deepEqual(rows(pick(pick(NONE, 2, plain), 4, shift)), [2, 3, 4]);
});

void test("Shift without an anchor is a plain click", () => {
  assert.deepEqual(rows(pick(NONE, 3, shift)), [3]);
});

void test("Ctrl+Shift adds a range to what is picked", () => {
  const s = pick(pick(pick(NONE, 0, plain), 5, ctrl), 7, { shift: true, toggle: true });
  assert.deepEqual(rows(s), [0, 5, 6, 7]);
});

void test("select all, also of nothing", () => {
  assert.deepEqual(rows(all(3)), [0, 1, 2]);
  assert.deepEqual(rows(all(0)), []);
});

void test("a menu on a picked row acts on all of them; on another row, on that one", () => {
  const s = pick(pick(NONE, 1, plain), 3, shift);
  assert.deepEqual(target(s, 2).rows, [1, 2, 3]);
  assert.deepEqual(target(s, 7).rows, [7]);
  assert.deepEqual(rows(target(s, 7).selection), [7]);
});

void test("a shorter list drops rows past its end", () => {
  const s = within(pick(pick(NONE, 1, plain), 6, shift), 4);
  assert.deepEqual(rows(s), [1, 2, 3]);
});

void test("rows land together before the row they are dropped on", () => {
  assert.deepEqual(movedTo([1, 4], 3), { at: 2, same: false });
  assert.deepEqual(movedTo([5], 0), { at: 0, same: false });
  assert.ok(movedTo([2], 2).same && movedTo([2], 3).same, "let go where it was");
  assert.ok(movedTo([2, 3], 3).same, "among themselves");
});
