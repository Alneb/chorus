import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "./api/client";
import { areaName, areaNames, land, named, nameOf, playsOf, sizes, under, whole, yearsOf, zoomed } from "./tasteMap.ts";

const place = (name: string, radius: number, years: [number, number][], x = 0, y = 0): Schemas["MapPlace"] => ({
  artist: { mbid: name, name, id: null, picture_url: null }, x, y, radius, area: 0, years: years.map(([year, plays]) => ({ year, plays })),
});
const all = [place("A", 1.35, [[2020, 90], [2022, 10]]), place("B", 0.6, [[2021, 9]])];

void test("a year's circles share one scale and never outgrow their room", () => {
  assert.deepEqual(yearsOf(all), [2020, 2021, 2022]);
  assert.equal(playsOf(all[0] ?? place("", 0, []), 2020), 90);
  assert.deepEqual(sizes(all), [1.35, 0.6]);
  const [a = 0, b = 0] = sizes(all, 2021);
  assert.ok(a < 0.2, "not played that year: a dot");
  assert.ok(b > a && b <= 0.6);
  assert.ok((sizes(all, 2020)[0] ?? 0) > (sizes(all, 2022)[0] ?? 0));
});

void test("everything is in the whole view, and coming nearer keeps the point under the pointer", () => {
  const v = whole([{ x: -10, y: 0, r: 1 }, { x: 10, y: 4, r: 1 }], 2);
  assert.ok(v.x < -11 && v.x + v.w > 11 && v.y < -1 && v.y + v.h > 5);
  assert.ok(Math.abs(v.w / v.h - 2) < 1e-9);
  const at = { x: 10, y: 4 };
  const near = zoomed(v, 2, at, v.w);
  assert.ok(Math.abs((at.x - near.x) / near.w - (at.x - v.x) / v.w) < 1e-9);
  assert.equal(zoomed(v, 0.5, at, v.w).w, v.w, "no farther than the whole");
});

void test("a finger finds the nearest, and nothing far away", () => {
  const circles = [{ x: 0, y: 0, r: 1 }, { x: 3, y: 0, r: 0.2 }];
  assert.equal(under(circles, { x: 0.5, y: 0 }, 0.4), 0);
  assert.equal(under(circles, { x: 2.7, y: 0 }, 0.4), 1);
  assert.equal(under(circles, { x: 1.9, y: 5 }, 0.4), undefined);
});

void test("names that would lie on another or on a circle are left out, the first keep theirs", () => {
  const view = { x: -10, y: -10, w: 20, h: 20 };
  const who = [{ x: 0, y: 0, r: 0.5, name: "The first" }, { x: 0.3, y: 0, r: 0.5, name: "Its neighbour" }, { x: 0, y: 0.1, r: 0.5, name: "One too many" }, { x: 5, y: 5, r: 0.5, name: "Far" }, { x: 50, y: 0, r: 1, name: "Outside" }];
  const names = who.map((w) => nameOf(w, 0.05));
  const said = named(names, [], view, 0.05);
  assert.deepEqual([...said.keys()], [0, 1, 3]);
  assert.ok((said.get(0)?.y ?? 0) > 0 && (said.get(1)?.y ?? 0) < 0, "under it, and over it where that is taken");
  assert.equal(named(names, [{ x: 5, y: 6, r: 1 }, { x: 5, y: 4, r: 1 }], view, 0.05).has(3), false, "another artist is there");
  const x = named([nameOf({ x: 9.9, y: 0, r: 0.5, name: "At the edge" }, 0.05)], [], view, 0.05).get(0)?.x ?? 0;
  assert.ok(x < 9 && x > 7, "moved in");
});

void test("an area's name stands among most of its artists, and one of two artists has none", () => {
  const places = [0, 1, 2, 90].map((x) => place(String(x), 1, [], x, x)).concat({ ...place("Alone", 1, []), area: 1 });
  const [first, ...others] = areaNames(places, [{ genre: "dub", artists: [] }, { genre: null, artists: ["Alone"] }], 0.05);
  assert.deepEqual([first?.name, first?.at[0]?.x, others.length], ["Dub", 2, 0]);
});

void test("an area is one land, and who is far from it an island", () => {
  assert.equal(land([]), "");
  assert.equal(land([{ x: 0, y: 0 }, { x: 4, y: 0 }, { x: 2, y: 0 }, { x: 90, y: 0 }]), "M0.00 0.00h.01M0.00 0.00L4.00 0.00M0.00 0.00L2.00 0.00M4.00 0.00h.01M4.00 0.00L2.00 0.00M2.00 0.00h.01M90.00 0.00h.01");
});

void test("an area is called by its genre, else by its artists", () => {
  assert.equal(areaName({ genre: "trip hop", artists: ["A", "B"] }), "Trip hop");
  assert.equal(areaName({ genre: null, artists: ["A", "B"] }), "A and B");
});
