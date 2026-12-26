import assert from "node:assert/strict";
import { test } from "node:test";
import { along, asks, field } from "./tasteField.ts";

void test("nobody stands on another, and who is liked more stands farther along", () => {
  const all = Array.from({ length: 144 }, (_, i) => ({ lean: i < 60 ? -1 : i < 130 ? 0.5 : 2, plays: i % 40 === 0 ? 46 : 1 }));
  for (const [long, broad] of [[1080, 400], [560, 350]] as const) {
    const { spots, long: length } = field(all, long, broad);
    for (const [i, a] of spots.entries()) {
      assert.ok(a.x >= a.r && a.x <= length - a.r && a.y >= a.r - 1 && a.y <= broad - a.r + 1, "in the field");
      for (const b of spots.slice(i + 1)) assert.ok(Math.hypot(a.x - b.x, a.y - b.y) >= a.r + b.r);
    }
    const mean = (from: number, to: number): number => spots.slice(from, to).reduce((n, s) => n + s.x, 0) / (to - from);
    assert.ok(mean(0, 60) < mean(60, 130) && mean(60, 130) < mean(130, 144));
  }
  assert.deepEqual(field([], 500, 300), { spots: [], long: 500 });
  assert.deepEqual(field(all, 460, 0), { spots: [], long: 460 }, "a page of no size yet");
});

void test("the middle is neither more nor less, and letting go near an end asks for it", () => {
  assert.deepEqual([along(-3), along(0), along(2)], [0, 0.5, 1]);
  assert.deepEqual([0.1, 0.5, 0.9].map(asks), [-1, 0, 1]);
});
