import assert from "node:assert/strict";
import { test } from "node:test";
import { isUndoKey, turned } from "./undoing.ts";

void test("loving many leaves those loved before out of the undo", () => {
  const loved = new Set(["b"]);
  assert.deepEqual(turned(["a", "b", "c"], (x) => loved.has(x)), { on: true, changed: ["a", "c"] });
});

void test("all loved already are let go, and an undo brings back all of them", () => {
  assert.deepEqual(turned(["a", "b"], () => true), { on: false, changed: ["a", "b"] });
});

void test("Ctrl+Z and Cmd+Z undo, but not in a field and not with Shift", () => {
  const key = { ctrlKey: true, metaKey: false, shiftKey: false, altKey: false, key: "z" };
  assert.ok(isUndoKey(key, false));
  assert.ok(isUndoKey({ ...key, ctrlKey: false, metaKey: true }, false));
  assert.ok(!isUndoKey(key, true));
  assert.ok(!isUndoKey({ ...key, shiftKey: true, key: "Z" }, false));
  assert.ok(!isUndoKey({ ...key, ctrlKey: false }, false));
});
