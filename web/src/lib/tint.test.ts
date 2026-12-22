import assert from "node:assert/strict";
import { test } from "node:test";
import { contrast, DEEP, pick, tinted, type Rgb } from "./tint.ts";

const px = (...some: [number, Rgb][]): number[] => some.flatMap(([n, c]) => Array.from({ length: n }, () => [...c, 255]).flat());

void test("a big vivid area wins over a small one and greys; a grey cover has no colour", () => {
  const c = pick(px([600, [128, 128, 128]], [300, [200, 30, 30]], [100, [30, 30, 220]]));
  assert.ok(c !== undefined && c[0] > 150 && c[1] < 60 && c[2] < 60, String(c));
  assert.equal(pick(px([1000, [90, 90, 95]], [10, [250, 0, 0]])), undefined);
  assert.equal(pick([]), undefined);
});

void test("a tinted ground is read as well, whatever the cover", () => {
  const themes: [Rgb, Rgb, Rgb][] = [[[17, 10, 5], [255, 248, 241], [255, 157, 61]], [[255, 210, 26], [31, 25, 0], [31, 25, 0]], [[163, 34, 10], [251, 246, 245], [255, 197, 61]]];
  for (const [ground, ink, accent] of themes)
    for (const cover of [[200, 30, 30], [20, 30, 90], [250, 240, 60], [90, 220, 140]] satisfies Rgb[]) {
      for (const most of [undefined, DEEP]) {
        const out = tinted(cover, ground, ink, accent, most);
        if (out === ground) continue;
        assert.ok(contrast(ink, out) >= 7 && contrast(accent, out) >= 4.5, `${String(cover)} on ${String(ground)}: ${String(out)}`);
      }
    }
  assert.notDeepEqual(tinted([200, 30, 30], [17, 10, 5], [255, 248, 241], [255, 157, 61]), [17, 10, 5]);
});
