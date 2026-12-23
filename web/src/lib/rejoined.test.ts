import assert from "node:assert/strict";
import { test } from "node:test";
import { joined } from "./rejoined.ts";

const rows = (ids: string): { id: string }[] => Array.from(ids, (id) => ({ id }));
const ids = (all: { id: string }[]): string => all.map((r) => r.id).join("");

void test("the first page read again goes on with what was below it, each row once", () => {
  const shown = rows("abcdef");
  assert.equal(ids(joined(rows("abc"), shown)), "abcdef");
  assert.equal(ids(joined(rows("xab"), shown)), "xabcdef", "a new one pushed c over the edge");
  assert.equal(ids(joined(rows("acd"), shown)), "acdef", "b was deleted, and d came up");
  assert.equal(ids(joined(rows("xyz"), shown)), "xyzabcdef", "a whole page is new");
  assert.equal(ids(joined(rows("abc"), [])), "abc", "nothing older was asked for");
});
