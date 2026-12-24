// The device picker's order. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Device } from "../player/types";
import { deviceLabel, deviceOrder, playingOn, whereabouts } from "./devices.ts";

/** Device ids are branded numbers; any will do here. */
const isId = (n: number): n is Device["id"] => n >= 0;
let next = 0;
function d(name: string, here = false): Device {
  next += 1;
  assert.ok(isId(next));
  return { id: next, name, here, chosen: false, reconnecting: false };
}

void test("this device comes first, the others by name", () => {
  assert.deepEqual(deviceOrder([d("Living room"), d("Phone", true), d("Kitchen")]).map((x) => x.name), ["Phone", "Kitchen", "Living room"]);
});

void test("devices of one name are told apart, the same way each time", () => {
  const [one, two, three] = [d("Chrome on Linux"), d("Chrome on Linux", true), d("Chrome on Linux")];
  const names = (all: Device[]): string[] => deviceOrder(all).map((x) => `${String(x.id - one.id)} ${x.name}`);
  assert.deepEqual(names([three, two, one]), ["1 Chrome on Linux", "0 Chrome on Linux 2", "2 Chrome on Linux 3"]);
  assert.deepEqual(names([one, three, two]), names([three, two, one]));
});

void test("the button names the chosen device", () => {
  assert.equal(playingOn([d("Phone", true), { ...d("Kitchen"), chosen: true }], true), "Kitchen");
  assert.equal(playingOn([], false), "This device");
  assert.equal(playingOn([], true), "Another device");
});

void test("a device that lost its connection says so", () => {
  assert.equal(deviceLabel(d("Phone", true)), "Phone (this one)");
  assert.equal(deviceLabel({ ...d("Kitchen"), reconnecting: true }), "Kitchen (reconnecting…)");
});

void test("the bar says where the music is, unless it is simply here", () => {
  const here = { devices: [{ ...d("Kitchen"), chosen: true }], elsewhere: false, movingTo: undefined, freshness: "current" } as const;
  assert.equal(whereabouts(here).said, undefined);
  assert.equal(whereabouts({ ...here, elsewhere: true }).said, "Playing on Kitchen");
  assert.equal(whereabouts({ ...here, elsewhere: true, movingTo: "Phone" }).said, "Moving to Phone…");
  assert.equal(whereabouts({ ...here, freshness: "checking" }).said, "Checking what plays…", "never yesterday's song as today's");
  assert.equal(whereabouts({ ...here, freshness: "remembered" }).said, "From last time, offline");
});
