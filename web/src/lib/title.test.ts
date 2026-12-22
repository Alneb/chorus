import assert from "node:assert/strict";
import { test } from "node:test";
import { titleParts } from "./title.ts";

void test("what is said of a recording stands apart, and nothing is lost", () => {
  for (const [title, song] of [
    ["Danza dell'autunno rosa (Directo Revenidas 2024, Vilaxoán)", "Danza dell'autunno rosa"],
    ["Epitaph - Live", "Epitaph"],
    ["Push (Live) [2019 Remaster]", "Push"],
    ["Time (Clock of the Heart)", "Time (Clock of the Heart)"],
    ["Live and Let Die", "Live and Let Die"],
    ["(Live)", "(Live)"],
    ["Alive - Oliver", "Alive - Oliver"],
    ["Red", "Red"],
  ] as const) {
    const parts = titleParts(title);
    assert.equal(parts.song, song, title);
    assert.equal(parts.song + parts.said, title);
  }
});
