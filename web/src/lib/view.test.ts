// The browser's copy of the shared rules gives the answers client-core gives
// (crates/chorus-client-core/tests/it/view_examples.rs reads the same file). `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import examples from "../../../crates/chorus-client-core/tests/view-examples.json" with { type: "json" };
import { arranged, choiceLine, choose, clock, coverEdge, lineAt, lineStart, orderName, orders, pictureOf, sameSong, type Choice, type ListKind, type Order } from "./view.ts";

const LISTS: readonly ListKind[] = ["library", "playlists", "playlist", "artist", "search", "discover", "album", "history", "loved", "device", "downloads"];

/** JSON gives plain strings: look the name up, so that an unknown one fails. */
function one<T extends string>(all: readonly T[], name: string): T {
  const found = all.find((x) => x === name);
  assert.ok(found !== undefined, `unknown name ${name}`);
  return found;
}
const list = (name: string): ListKind => one(LISTS, name);
const order = (name: string): Order => one(LISTS.flatMap(orders), name);
const choice = (c: { by: string; reversed: boolean }): Choice => ({ by: order(c.by), reversed: c.reversed });

void test("each list has its orders under their names", () => {
  assert.deepEqual(Object.keys(examples.orders).sort(), [...LISTS].sort());
  for (const [name, expected] of Object.entries(examples.orders)) {
    assert.deepEqual(orders(list(name)).map((by) => [by, orderName(list(name), by)]), expected, name);
  }
});

void test("a choice is said and turned the same way", () => {
  for (const e of examples.lines) assert.equal(choiceLine(list(e.list), choice(e)) ?? null, e.line);
  for (const e of examples.choose) assert.deepEqual(choose(choice(e.from), order(e.by)), choice(e.to));
});

void test("rows sort the same", () => {
  for (const e of examples.sorts) {
    const rows = e.rows.map((keys, i) => ({ keys, i }));
    const readings = new Map(Object.entries("readings" in e ? e.readings : {}));
    assert.deepEqual(arranged(rows, (r) => r.keys, choice(e), (name) => readings.get(name)).map((r) => r.i), e.order, e.why);
  }
});

void test("the line being sung, and where a line starts", () => {
  const { starts, at, seeks } = examples.lyrics;
  for (const e of at) assert.equal(lineAt(starts, e.offset, e.position), e.line ?? -1, JSON.stringify(e));
  for (const e of seeks) assert.equal(lineStart(starts[e.line] ?? NaN, e.offset), e.to, JSON.stringify(e));
});

void test("clocks", () => {
  for (const [ms, text] of examples.clocks) assert.equal(clock(Number(ms)), text);
});

void test("a stream of a song the library has is told by its words and length", () => {
  const mine = { title: "Teardrop", artist: "Massive Attack", length: 330_000 };
  assert.ok(sameSong(mine, { title: "teardrop", artist: "massive attack", length: 332_000 }));
  assert.ok(!sameSong(mine, { ...mine, title: "Teardrop (Live)" }));
  assert.ok(!sameSong(mine, { ...mine, length: 245_000 }));
  assert.ok(!sameSong(mine, { ...mine, length: null }), "unknown is not the same");
});

void test("a cover is asked for at the server's edges, so views share it", () => {
  for (const [px, edge] of examples.cover_edges) assert.equal(coverEdge(Number(px)) ?? null, edge);
});

void test("a picture is the same one under another signature, not at another size or of another album", () => {
  const [week, next] = ["/cover/a?s=d1&exp=7&sig=x&size=256", "/cover/a?s=d1&exp=14&sig=y&size=256"];
  assert.equal(pictureOf(week), pictureOf(next));
  assert.equal(pictureOf(week), pictureOf("/cover/a?size=256"), "the app's mirror signs nothing");
  for (const other of ["/cover/a?s=d1&exp=7&sig=x&size=64", "/cover/b?size=256", "/cover/a"]) assert.notEqual(pictureOf(week), pictureOf(other));
  assert.notEqual(pictureOf("/api/pictures?of=a&sig=x"), pictureOf("/api/pictures?of=b&sig=x"));
});
