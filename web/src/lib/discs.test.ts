import assert from "node:assert/strict";
import { test } from "node:test";
import { discHeads } from "./discs.ts";

const rows = (...discs: (number | null)[]): { disc: number | null }[] => discs.map((disc) => ({ disc }));

void test("each disc of an album has its heading", () => {
  assert.deepEqual([...discHeads(rows(1, 1, 2, 2, 3))], [[0, 1], [2, 2], [4, 3]]);
});

void test("an album of one disc has none, whether its number is known or not", () => {
  assert.equal(discHeads(rows(1, null, 1)).size, 0);
  assert.equal(discHeads([]).size, 0);
});

void test("among the songs that are missing, a disc begins at the first of them", () => {
  const some = [{ disc: 1, here: true }, { disc: 1, here: false }, { disc: 2, here: true }, { disc: 2, here: false }];
  assert.deepEqual([...discHeads(some, (t) => !t.here)], [[1, 1], [3, 2]]);
  assert.deepEqual([...discHeads(some.slice(0, 3), (t) => !t.here)], [[1, 1]], "which disc it is still matters");
});
