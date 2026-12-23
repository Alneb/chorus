import assert from "node:assert/strict";
import { test } from "node:test";
import { comesLater, isNone } from "./noPicture.ts";

const answers = (...statuses: number[]) => {
  const asked: string[] = [];
  const ask = (url: string): Promise<{ status: number; ok: boolean }> => {
    asked.push(url);
    const status = statuses[asked.length - 1] ?? 404;
    return Promise.resolve({ status, ok: status === 200 });
  };
  return { asked, ask };
};

void test("only the server's own word means there is no picture", async () => {
  assert.equal(await isNone("/a", answers(404).ask), true);
  assert.equal(await isNone("/a", answers(503).ask), false);
  assert.equal(await isNone("/a", () => Promise.reject(new Error("away"))), false);
});

void test("a picture that isn't there yet is asked for twice more, once for all covers", async () => {
  const late = answers(404, 200);
  assert.deepEqual(await Promise.all([comesLater("/late", late.ask, [0, 0]), comesLater("/late", late.ask, [0, 0])]), [true, true]);
  assert.equal(late.asked.length, 2);
  const never = answers();
  assert.equal(await comesLater("/never", never.ask, [0, 0]), false);
  assert.equal(await comesLater("/never", never.ask, [0, 0]), false);
  assert.equal(never.asked.length, 2);
});

void test("a page open for long asks again for a picture there was none of", async () => {
  const late = answers(404, 200);
  assert.equal(await comesLater("/days", late.ask, [0], 0), false);
  assert.equal(await comesLater("/days", late.ask, [0], 0), true);
});
