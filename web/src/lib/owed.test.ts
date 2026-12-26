import assert from "node:assert/strict";
import { mock, test } from "node:test";
import { Owed } from "./owed.ts";

/** Lets what was promised so far happen. */
const settle = async (): Promise<void> => { for (let i = 0; i < 5; i++) await Promise.resolve(); };

await test("a reading that fails is tried again until it succeeds, less and less often", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  let reads = 0;
  const owed = new Owed<"likes">(() => (++reads < 4 ? Promise.reject(new Error("away")) : Promise.resolve()));
  owed.ask("likes");
  await settle();
  mock.timers.tick(5_000);
  await settle();
  assert.equal(reads, 2);
  mock.timers.tick(5_000);
  await settle();
  assert.equal(reads, 2, "twice as long after the second");
  mock.timers.tick(5_000);
  await settle();
  assert.equal(reads, 3);
  owed.retry();
  await settle();
  assert.equal(reads, 4, "the server is back: at once");
  mock.timers.tick(1_000_000);
  await settle();
  assert.equal(reads, 4);
  mock.timers.reset();
});

await test("what changes while it is read is read once more after it", async () => {
  const waiting: (() => void)[] = [];
  const owed = new Owed<"likes">(() => new Promise<void>((done) => { waiting.push(done); }));
  owed.ask("likes");
  owed.ask("likes");
  owed.ask("likes");
  assert.equal(waiting.length, 1);
  waiting[0]?.();
  await settle();
  assert.equal(waiting.length, 2);
  waiting[1]?.();
  await settle();
  assert.equal(waiting.length, 2);
});
