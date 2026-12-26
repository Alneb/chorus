import assert from "node:assert/strict";
import test from "node:test";
import { LATEST, newsFor, type News } from "./news.ts";

const one = (version: string, ...items: Partial<News["items"][number]>[]): News =>
  ({ version, title: `New in ${version}`, lead: "", items: items.map((i, n) => ({ icon: "mix", title: `${version} ${String(n)}`, text: "", ...i })) });
const titles = (n: News | undefined): string[] | undefined => n?.items.map((i) => i.title);

void test("the welcome comes first, then only what is new, once", () => {
  const all = [one("1", {}), one("2", {}), one("3", {})];
  assert.deepEqual(titles(newsFor(null, true, "browser", all)), ["1 0"]);
  assert.deepEqual(titles(newsFor("1", true, "browser", all)), ["3 0", "2 0"]);
  assert.equal(newsFor("3", true, "browser", all), undefined);
});

void test("nobody is told of what they can't use", () => {
  const all = [one("1", { who: "adds" }, { who: "listens" }, { on: ["phone"] })];
  assert.deepEqual(titles(newsFor(null, true, "browser", all)), ["1 0"]);
  assert.deepEqual(titles(newsFor(null, false, "phone", all)), ["1 1", "1 2"]);
  assert.equal(newsFor(null, true, "browser", [one("1", { on: ["phone"] })]), undefined);
});

void test("everybody has a welcome that is no wall of text", () => {
  for (const adds of [true, false]) {
    for (const on of ["browser", "computer", "phone"] as const) {
      const n = newsFor(null, adds, on)?.items.length ?? 0;
      assert.ok(n >= 3 && n <= 6, `${on}: ${String(n)}`);
    }
  }
  assert.equal(newsFor(LATEST, true, "phone"), undefined);
});
