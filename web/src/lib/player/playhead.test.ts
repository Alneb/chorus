// The position between reports. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { HOLD_MS, Playhead } from "./playhead.ts";

void test("it runs while the song plays and rests while it doesn't", () => {
  const p = new Playhead();
  p.said(10_000, true, 0);
  assert.equal(p.at(500), 10_500);
  p.said(11_000, false, 1000);
  assert.equal(p.at(9000), 11_000);
});

void test("a report a little late doesn't make it jump", () => {
  const p = new Playhead();
  p.said(10_000, true, 0);
  p.said(10_600, true, 1000); // 400 ms late
  assert.equal(p.at(1000), 10_900);
  for (let t = 2000; t <= 12_000; t += 1000) p.said(9600 + t, true, t);
  assert.ok(Math.abs(p.at(12_000) - 21_600) < 30, "and it comes to agree");
});

void test("another song or a seek elsewhere is followed at once", () => {
  const p = new Playhead();
  p.said(100_000, true, 0);
  p.said(0, true, 1000);
  assert.equal(p.at(1000), 0);
});

void test("a seek here stays until the player says the same, or too long passed", () => {
  const p = new Playhead();
  p.said(10_000, true, 0);
  p.went(60_000, 0);
  p.said(10_100, true, 100);
  assert.equal(p.at(100), 60_100);
  p.said(60_050, true, 300);
  p.said(5000, true, 400);
  assert.equal(p.at(400), 5000, "confirmed: later reports count again");
  p.went(60_000, 1000);
  p.said(7000, true, 1000 + HOLD_MS);
  assert.equal(p.at(1000 + HOLD_MS), 7000, "it never happened");
});

void test("it runs as fast as the song plays", () => {
  const p = new Playhead();
  p.said(10_000, true, 0, 150);
  assert.equal(p.at(1000), 11_500);
  p.said(20_000, true, 7000, 50);
  assert.equal(p.at(9000), 21_375, "from where it was shown, a little nearer to what was said");
});

void test("a pause shows at once", () => {
  const p = new Playhead();
  p.said(10_000, true, 0);
  p.turned(false, 1000);
  assert.equal(p.at(5000), 11_000);
});
