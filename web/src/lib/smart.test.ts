import assert from "node:assert/strict";
import { test } from "node:test";
import { blank, draftOf, FIRST, ruleOf, rulesOf, type Rules } from "./smart.ts";

void test("rules come back from the editor as they went in", () => {
  const rules: Rules = {
    meets: "any",
    rules: [
      { about: "artist", how: "is_not", text: "Burial" },
      { about: "year", from: 1990, to: null },
      { about: "stars", from: 4, to: 5 },
      { about: "heard", within_days: 90, yes: false },
      { about: "owned", yes: false },
    ],
    order: "random",
    limit: 50,
  };
  assert.deepEqual(rulesOf(draftOf(rules)), rules);
  assert.deepEqual(rulesOf(draftOf(FIRST)), FIRST);
});

void test("a row that is not complete is no rule", () => {
  assert.equal(ruleOf({ ...blank("title"), text: "  " }), undefined);
  assert.equal(ruleOf(blank("year")), undefined);
  assert.equal(ruleOf({ ...blank("year"), from: "2000", to: "1990" }), undefined);
  assert.equal(ruleOf({ ...blank("stars"), from: "6" }), undefined);
  assert.equal(ruleOf({ ...blank("plays"), from: "many" }), undefined);
  assert.equal(ruleOf({ ...blank("added"), days: "0" }), undefined);
  assert.deepEqual(ruleOf({ ...blank("plays"), to: "0" }), { about: "plays", from: null, to: 0 });
});

void test("nothing to save while one row or the limit is wrong", () => {
  const good = draftOf(FIRST);
  assert.equal(rulesOf({ ...good, rows: [] }), undefined);
  assert.equal(rulesOf({ ...good, rows: [...good.rows, blank("genre")] }), undefined);
  assert.equal(rulesOf({ ...good, limit: "x" }), undefined);
});
