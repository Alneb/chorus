import assert from "node:assert/strict";
import { test } from "node:test";
import { Pages } from "./pages.ts";

const later = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

void test("the end in sight while a page is on its way asks for nothing twice and blocks nothing", async () => {
  const asked: number[] = [];
  let shown: readonly number[] = [];
  const pages = new Pages<number>({
    read: async (offset) => {
      asked.push(offset);
      await later(5);
      return { items: [offset, offset + 1], last: offset >= 4 };
    },
    show: (items) => { shown = items; },
  });
  const all = pages.again();
  // The decade selector froze the page here (owner, 2026-12-16).
  await pages.near(true);
  await all;
  assert.deepEqual(asked, [0, 2, 4]);
  assert.deepEqual(shown, [0, 1, 2, 3, 4, 5]);
});

void test("the answer for a list no longer asked for is dropped", async () => {
  let wait = 20;
  let name = "old";
  let shown: readonly string[] = [];
  const pages = new Pages<string>({
    read: async () => {
      const mine = name;
      await later(wait);
      return { items: [mine], last: true };
    },
    show: (items) => { shown = items; },
  });
  const old = pages.again();
  [wait, name] = [1, "new"];
  await pages.again();
  await old;
  assert.deepEqual(shown, ["new"]);
});

void test("a failed page can be asked for again", async () => {
  let fails = true;
  let shown: readonly number[] = [];
  const pages = new Pages<number>({
    read: () => (fails ? Promise.reject(new Error("away")) : Promise.resolve({ items: [1], last: true })),
    show: (items) => { shown = items; },
  });
  await assert.rejects(pages.near(true));
  fails = false;
  await pages.near(true);
  assert.deepEqual(shown, [1]);
});

void test("what was known is shown until the answer is here, never after it", async () => {
  const run = async (known: number, answer: number): Promise<string[]> => {
    const shown: string[] = [];
    const pages = new Pages<string>({
      read: async () => { await later(answer); return { items: ["now"], last: true }; },
      last: async () => { await later(known); return ["before"]; },
      show: (items) => { shown.push(items.join()); },
    });
    await pages.again();
    await later(30);
    return shown;
  };
  assert.deepEqual(await run(1, 20), ["before", "now"]);
  assert.deepEqual(await run(20, 1), ["now"]);
});

void test("a page that failed is asked for again, and the error of a list no longer asked for is dropped", async () => {
  let broken = true;
  let shown: readonly number[] = [];
  const pages = new Pages<number>({
    read: async (offset) => {
      const fails = broken;
      await later(5);
      if (fails) throw new Error("no connection");
      return { items: [offset], last: offset >= 1 };
    },
    show: (items) => { shown = items; },
  });
  await assert.rejects(pages.again(), /no connection/);
  const old = pages.again();
  broken = false;
  await pages.again();
  await old;
  assert.deepEqual(shown, [0]);
  await pages.more();
  assert.deepEqual(shown, [0, 1]);
});
