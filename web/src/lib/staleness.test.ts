import assert from "node:assert/strict";
import { test } from "node:test";
import { idsIn, libraryChange, stale } from "./staleness.ts";

void test("background work drops only the answers that show what it changed", () => {
  const a = "0b0e2a4c-1111-4222-8333-944455556666";
  const b = "0b0e2a4c-1111-4222-8333-944455557777";
  assert.equal(libraryChange([{ entity: "listen", id: a, op: "upsert" }], false), undefined);
  assert.deepEqual(libraryChange([{ entity: "assets", recording: a }, { entity: "release", id: b, op: "upsert" }], false), { all: false, ids: new Set([a, b]) });
  assert.deepEqual(libraryChange([{ entity: "recording", id: a, op: "delete" }], false), { all: true });
  assert.deepEqual(libraryChange([{ entity: "copy_rules" }], false), { all: true });
  assert.deepEqual(libraryChange([], true), { all: true });
});

void test("an answer is stale when it shows a changed id; a listing whenever anything changed", () => {
  const a = "0b0e2a4c-1111-4222-8333-944455556666";
  const shows = idsIn({ items: [{ id: a.toUpperCase(), title: "x" }], n: 3 });
  assert.deepEqual(shows, new Set([a]));
  const other = { all: false, ids: new Set(["0b0e2a4c-1111-4222-8333-000000000000"]) } as const;
  assert.ok(!stale("k", shows, false, other), "an unrelated update keeps the page");
  assert.ok(stale("k", shows, true, other), "a listing may have gained a row");
  assert.ok(stale("k", shows, false, { all: false, ids: new Set([a]) }));
  assert.ok(stale(a, new Set(), false, { all: false, ids: new Set([a]) }), "the key itself changed");
  assert.ok(stale("k", undefined, false, other), "still being asked: its ids are not known");
  assert.ok(stale("k", shows, false, { all: true }));
});
