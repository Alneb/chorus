import assert from "node:assert/strict";
import { test } from "node:test";
import { Rows } from "./rows.ts";

function list(length: number, size: number) {
  const asked: number[] = [];
  let broken = false;
  let shown: readonly number[] = [];
  const rows = new Rows<number>({
    size,
    read: async (offset) => {
      asked.push(offset);
      await Promise.resolve();
      if (broken) throw new Error("no connection");
      return Array.from({ length: Math.min(size, length - offset) }, (_, i) => offset + i);
    },
    show: (items) => { shown = items; },
  });
  return { rows, asked, shown: () => shown, breaks: (is: boolean) => { broken = is; } };
}

void test("a song near the end of the first page plays on into the next ones, not to the end of thousands", async () => {
  const l = list(5000, 200);
  await l.rows.more();
  const queue = await l.rows.from(190);
  assert.equal(queue.length, 800);
  assert.equal(queue[190], 190);
  assert.equal(l.shown().length, 800);
});

void test("all of a list is read once, and a page asked for twice at the same time once", async () => {
  const l = list(450, 200);
  await Promise.all([l.rows.more(), l.rows.more()]);
  assert.deepEqual(l.asked, [0]);
  assert.equal((await l.rows.all()).length, 450);
  await l.rows.more();
  assert.deepEqual(l.asked, [0, 200, 400]);
});

void test("after a page that failed the same one is asked for again", async () => {
  const l = list(300, 200);
  await l.rows.more();
  l.breaks(true);
  await assert.rejects(l.rows.more(), /no connection/);
  l.breaks(false);
  await l.rows.more();
  assert.deepEqual(l.asked, [0, 200, 200]);
  assert.equal(l.shown().length, 300);
});
