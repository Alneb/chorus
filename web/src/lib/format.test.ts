import assert from "node:assert/strict";
import { test } from "node:test";
import { date, day, initial, playedLine, span, spelt } from "./format.ts";

void test("the API's names are spelt as people write them", () => {
  assert.deepEqual(["re_recording", "dj_mix", "a_cappella", "live"].map(spelt), ["re-recording", "DJ mix", "a cappella", "live"]);
});

void test("how often something was played is said as one says it", () => {
  const at = (y: number, m: number, d: number): number => new Date(y, m - 1, d, 13).getTime();
  const now = at(2026, 12, 23);
  assert.equal(playedLine(0, 0, 0, now), "Not played yet");
  assert.equal(playedLine(1, at(2026, 12, 22), at(2026, 12, 22), now), "Played once, yesterday");
  assert.equal(playedLine(3, now, now, now), "Played 3 times, all today");
  assert.equal(playedLine(1234, at(2019, 5, 4), at(2026, 12, 3), now), "Played 1,234 times, first on 4 May 2019, last on 3 December");
});

void test("a day to come is named by its date, with the year when it is another one", () => {
  const now = new Date(2026, 11, 23, 12).getTime();
  assert.equal(date(new Date(2026, 11, 30).getTime(), now), "30 December");
  assert.equal(date(new Date(2027, 0, 22).getTime(), now), "22 January 2027");
  assert.equal(day(new Date(2026, 10, 3).getTime(), now), "3 November");
});

void test("a length keeps its minutes while they matter", () => {
  const minutes = (n: number): string => span(n * 60_000);
  assert.deepEqual([1, 59, 60, 75, 119, 600, 24 * 60 + 20].map(minutes), ["1 minute", "59 minutes", "1 hour", "1 h 15 min", "1 h 59 min", "10 hours", "24 hours"]);
});

void test("a letter stands for a name, whatever signs it begins with", () => {
  assert.deepEqual(["burial", "(What’s the Story)", "“Heroes”", "¿Téo?", "éclair", "65daysofstatic", "𐐨x", "!!!", ""].map(initial), ["B", "W", "H", "T", "É", "6", "𐐀", "♪", "♪"]);
});
