import assert from "node:assert/strict";
import { test } from "node:test";
import { untilOver } from "./follow.ts";

void test("a look that fails doesn't end the watching; the end of the work does", async () => {
  const said: (boolean | Error)[] = [false, new Error("away"), new Error("away"), false, true, false];
  let looks = 0;
  await untilOver(() => {
    const now = said[looks++];
    return now instanceof Error ? Promise.reject(now) : Promise.resolve(now === true);
  }, () => false, 0);
  assert.equal(looks, 5);
});

void test("a server that stays away is told in the end, and a page that is left stops", async () => {
  let looks = 0;
  const away = (): Promise<boolean> => {
    looks += 1;
    return Promise.reject(new Error("away"));
  };
  await assert.rejects(untilOver(away, () => false, 0), /away/);
  assert.equal(looks, 30);
  await untilOver(away, () => true, 0);
  assert.equal(looks, 30);
});
