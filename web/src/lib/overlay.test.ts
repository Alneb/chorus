import assert from "node:assert/strict";
import { test } from "node:test";
import { Overlay } from "./overlay.ts";

const all = (...rows: [string, string][]): Map<string, string> => new Map(rows);

await test("a list asked for before a heart was pressed doesn't take it off", () => {
  const shown = all();
  const marks = new Overlay(shown);
  const early = marks.asks();
  const press = marks.change("song", "love");
  early(all());
  assert.equal(shown.get("song"), "love", "not answered yet");
  const during = marks.asks();
  press.taken();
  during(all());
  assert.equal(shown.get("song"), "love", "asked for before the server had it");
  marks.asks()(all());
  assert.equal(shown.get("song"), undefined, "somebody else took it away later");
});

await test("of two lists the one asked for last counts, whichever comes last", () => {
  const shown = all();
  const marks = new Overlay(shown);
  const [first, second] = [marks.asks(), marks.asks()];
  second(all(["song", "love"]));
  first(all());
  assert.equal(shown.get("song"), "love");
});

await test("refused, it shows what the server has, not what was pressed before", () => {
  const shown = all();
  const marks = new Overlay(shown);
  const [love, hate] = [marks.change("song", "love"), marks.change("song", "hate")];
  love.refused();
  assert.equal(shown.get("song"), "hate");
  hate.refused();
  assert.equal(shown.get("song"), undefined, "neither was taken");
  const again = marks.change("song", "love");
  again.taken();
  marks.change("song", undefined).refused();
  assert.equal(shown.get("song"), "love");
});
