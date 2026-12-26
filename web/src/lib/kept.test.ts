import assert from "node:assert/strict";
import { test } from "node:test";
import { Kept } from "./kept.ts";
import { EVERYTHING } from "./staleness.ts";

await test("an answer asked for before a change is kept nowhere once a newer one was asked for", async () => {
  const waiting: ((value: string) => void)[] = [];
  const told: string[] = [];
  const kept = new Kept<"all", string>(() => new Promise((done) => { waiting.push(done); }), { told: (_key, value) => { told.push(value); } });
  const old = kept.ask("all");
  assert.equal(kept.forget(EVERYTHING), true);
  const now = kept.ask("all");
  waiting[1]?.("new");
  waiting[0]?.("old");
  assert.deepEqual([await old, await now], ["old", "new"]);
  assert.deepEqual(told, ["new"]);
  assert.equal(await kept.ask("all"), "new");
  assert.equal(waiting.length, 2);
});

await test("one that failed is asked for again, and doesn't drop the one after it", async () => {
  let fail = true;
  const kept = new Kept<"all", string>(() => (fail ? Promise.reject(new Error("away")) : Promise.resolve("here")));
  await assert.rejects(kept.ask("all"));
  fail = false;
  assert.equal(await kept.ask("all"), "here");
});
