import assert from "node:assert/strict";
import { test } from "node:test";
import { isNarrow, shownIn, template, type Column } from "./columns.ts";

const ALL: readonly Column[] = ["cover", "artist", "album", "year", "format"];

void test("the year goes first, then the format, and a phone keeps the cover and the artist", () => {
  assert.deepEqual(shownIn(900, ALL), ALL);
  assert.deepEqual(shownIn(700, ALL), ["cover", "artist", "album", "format"]);
  assert.deepEqual(shownIn(600, ALL), ["cover", "artist", "album"]);
  assert.deepEqual(shownIn(400, ALL), ["cover", "artist"]);
});

void test("a list not measured yet is no phone's", () => {
  assert.equal(isNarrow(0), false);
  assert.equal(isNarrow(559), true);
});

void test("the columns are as many as the row has cells", () => {
  const has = (...some: Column[]) => (c: Column): boolean => some.includes(c);
  assert.equal(template(has("cover"), { narrow: true, grips: false }), "40px minmax(0, 2.4fr) 40px 40px");
  assert.equal(template(has("album", "format"), { narrow: false, grips: true }), "36px minmax(0, 2.4fr) minmax(0, 1.6fr) 128px 40px 52px 40px 44px");
});
