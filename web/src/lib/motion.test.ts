import assert from "node:assert/strict";
import { test } from "node:test";
import { motionOf } from "./motion.ts";

void test("the playing screen comes up and goes down; other pages come in or go back", () => {
  assert.equal(motionOf("/albums", "/now", false), "up");
  assert.equal(motionOf("/now", "/albums", true), "down");
  assert.equal(motionOf("/now", "/album/x", false), "down");
  assert.equal(motionOf("/now", "/now/more", false), undefined);
  assert.equal(motionOf("/now/more", "/album/x", false), "down");
  assert.equal(motionOf("/albums", "/album/x", false), "in");
  assert.equal(motionOf("/album/x", "/albums", true), "back");
});
