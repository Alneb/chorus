import assert from "node:assert/strict";
import { test } from "node:test";
import type { QueueEntry } from "../player/types";
import { land, lineUp, type Row } from "./lineup.ts";

// eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- a test's own ids
const e = (n: number): QueueEntry => ({ id: n, track: String(n) }) as unknown as QueueEntry;
const told = (rows: readonly Row[]): string => rows.map((r) => ("head" in r ? r.head.charAt(0).toUpperCase() : String(r.entry.id))).join(" ");
const held = (...ns: number[]): Set<QueueEntry["id"]> => new Set(ns.map((n) => e(n).id));

void test("a row goes where it is let go, and joins the part it lands in", () => {
  const rows = lineUp([e(1), e(2)], [e(3), e(4), e(5)]);
  assert.equal(told(rows), "Q 1 2 F 3 4 5");
  const within = land(rows, 6, 4, held(5));
  assert.deepEqual([told(within?.rows ?? []), within?.beside, within?.after], ["Q 1 2 F 5 3 4", 3, false]);
  const up = land(rows, 5, 2, held(4));
  assert.deepEqual([told(up?.rows ?? []), up?.beside, up?.after], ["Q 1 4 2 F 3 5", 1, true]);
  const out = land(rows, 1, 6, held(1));
  assert.deepEqual([told(out?.rows ?? []), out?.beside, out?.after], ["Q 2 F 3 4 5 1", 5, true]);
});

void test("never above the first heading, and the same place is no move", () => {
  const rows = lineUp([], [e(3), e(4)]);
  assert.equal(told(land(rows, 2, 0, held(4))?.rows ?? []), "F 4 3");
  assert.equal(land(rows, 1, 1, held(3)), undefined);
  assert.equal(land(rows, 0, 1, held(3)), undefined, "a heading isn't held");
});

void test("several go together in their order, and an empty part loses its heading", () => {
  const rows = lineUp([e(1)], [e(3), e(4), e(5)]);
  const got = land(rows, 5, 2, held(3, 5));
  assert.deepEqual([told(got?.rows ?? []), got?.entries], ["Q 1 3 5 F 4", [3, 5]]);
  assert.equal(told(land(rows, 1, 4, held(1))?.rows ?? []), "F 3 4 1 5");
});
