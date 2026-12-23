import assert from "node:assert/strict";
import { test } from "node:test";
import { missingSaid } from "./holes.ts";

const hole = (number: number, title: string | null = null, disc = 1): { disc: number; number: number; title: string | null } => ({ disc, number, title });

void test("songs an album lacks are named, or counted in runs", () => {
  assert.equal(missingSaid([hole(2, "Two"), hole(4), hole(5), hole(6), hole(9)]), "2 “Two”, 4 to 6, 9");
  assert.equal(missingSaid([{ disc: 1, number: 4 }, { disc: 1, number: 5 }]), "4 to 5", "a name left out is no name");
  assert.equal(missingSaid([hole(3), hole(1, null, 2)]), "3 (disc 1), 1 (disc 2)");
  assert.equal(missingSaid([1, 3, 5, 7, 9, 11, 13, 15].map((n) => hole(n))), "1, 3, 5, 7, 9, 11 and 2 more");
});
