import assert from "node:assert/strict";
import test from "node:test";
import type { Schemas } from "./api/client";
import { boughtCards, wishCards } from "./bandcampCards.ts";

// eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- a made-up id
const album = (id: string): Schemas["ReleaseUid"] => id as Schemas["ReleaseUid"];

void test("an album that was bought or wished for twice is one card", () => {
  const sale = (title: string, id: string | null): Schemas["PurchaseDto"] => ({ id: title, title, artist: "A Band", album: id === null ? null : album(id), state: "there" });
  const bought = boughtCards([sale("Tides", "1"), sale("Tides on vinyl", "1"), sale("Not here yet", null), sale("Else", "2")]);
  assert.deepEqual(bought.map((c) => c.title), ["Tides", "Else"]);
  const wish = (title: string, ours: string | null, url: string): Schemas["WishDto"] => ({ title, artist: "A Band", ours: ours === null ? null : album(ours), url });
  const wished = wishCards([wish("Low", "3", "a"), wish("Low (Deluxe)", "3", "b"), wish("One", null, "c"), wish("Two", null, "d"), wish("Tides", "1", "e")], new Map([["1", null]]));
  assert.deepEqual(wished.map((c) => c.title), ["Low", "One", "Two"]);
});
