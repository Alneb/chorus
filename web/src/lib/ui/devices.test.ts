// The device picker's order. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Device } from "../player/types";
import { deviceOrder, playingOn } from "./devices.ts";

/** Device ids are branded numbers; any will do here. */
const isId = (n: number): n is Device["id"] => n >= 0;
let next = 0;
function d(name: string, here = false): Device {
  next += 1;
  assert.ok(isId(next));
  return { id: next, name, here, chosen: false };
}

void test("this device comes first, the others by name", () => {
  assert.deepEqual(deviceOrder([d("Living room"), d("Phone", true), d("Kitchen")]).map((x) => x.name), ["Phone", "Kitchen", "Living room"]);
});

void test("the button names the chosen device", () => {
  assert.equal(playingOn([d("Phone", true), { ...d("Kitchen"), chosen: true }], true), "Kitchen");
  assert.equal(playingOn([], false), "This device");
  assert.equal(playingOn([], true), "Another device");
});
