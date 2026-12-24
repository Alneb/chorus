import assert from "node:assert/strict";
import { test } from "node:test";
import { cell, edits, pasted, shown, type Row, type Tag } from "./tagTable.ts";

const TAGS: readonly Tag[] = ["track_number", "title", "genre"];
const row = (file: number, title: string, ...genre: string[]): Row => ({ file, tags: [{ field: "title", values: [title] }, ...(genre.length === 0 ? [] : [{ field: "genre" as const, values: genre }])] });
const one = row(7, "One", "Dub", "Ambient");
const rows = [one, row(8, "Two"), row(9, "Three")];

void test("a cell shows all values of a tag", () => {
  assert.deepEqual(TAGS.map((t) => shown(one, t)), ["", "One", "Dub; Ambient"]);
});

void test("only what is another value than the file's is written", () => {
  const typed = new Map([[cell(7, "title"), "One "], [cell(7, "genre"), "Dub;  Ambient"], [cell(8, "title"), "Second"], [cell(9, "title"), ""], [cell(9, "genre"), ""]]);
  assert.deepEqual(edits(rows, TAGS, typed), [
    { file: 8, set: [{ field: "title", values: ["Second"] }] },
    { file: 9, set: [{ field: "title", values: [] }] },
  ]);
});

void test("a semicolon in a title is part of it", () => {
  assert.deepEqual(edits(rows, TAGS, new Map([[cell(8, "title"), "Two; Again"]])), [{ file: 8, set: [{ field: "title", values: ["Two; Again"] }] }]);
});

void test("pasted lines go down the rows, tabs across the columns, and what is over the edge is left out", () => {
  assert.deepEqual(pasted("a\nb\r\nc\n", rows, TAGS, { row: 1, tag: "title" }), [[cell(8, "title"), "a"], [cell(9, "title"), "b"]]);
  assert.deepEqual(pasted("1\tA\n2\tB", rows, TAGS, { row: 0, tag: "track_number" }), [[cell(7, "track_number"), "1"], [cell(7, "title"), "A"], [cell(8, "track_number"), "2"], [cell(8, "title"), "B"]]);
  assert.equal(pasted("only words\n", rows, TAGS, { row: 0, tag: "title" }), undefined);
});
