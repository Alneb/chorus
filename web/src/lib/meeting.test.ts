import assert from "node:assert/strict";
import { test } from "node:test";
import { Meeting } from "./meeting.ts";

void test("a device that comes back is known by its own name before it hears who plays", () => {
  const meeting = new Meeting<string>();
  // A new connection, which nobody has named yet; the device it is waits for it to come back.
  meeting.welcome(9);
  assert.equal(meeting.devices([7]), undefined);
  meeting.player("7 plays");
  meeting.welcome(7);
  meeting.player("7 is paused");
  assert.deepEqual(meeting.devices([7, 8]), { me: 7, player: "7 is paused" });
});

void test("a new device is listed as what it was greeted as", () => {
  const meeting = new Meeting<string>();
  assert.equal(meeting.devices([8]), undefined);
  meeting.welcome(9);
  assert.deepEqual(meeting.devices([8, 9]), { me: 9, player: undefined });
});
