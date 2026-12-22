import assert from "node:assert/strict";
import { test } from "node:test";
import { Pulse } from "./pulse.ts";

void test("a server that said it is there and then says nothing for half a minute is gone", () => {
  const pulse = new Pulse();
  pulse.opened();
  pulse.beat(0, false);
  pulse.beat(10_000, true);
  assert.equal(pulse.isGone(39_000), false);
  assert.equal(pulse.isGone(41_000), true);
  pulse.beat(41_000, false);
  assert.equal(pulse.isGone(60_000), false);
});

void test("an older server, which never says so, isn't taken for gone", () => {
  const pulse = new Pulse();
  pulse.opened();
  pulse.beat(0, false);
  assert.equal(pulse.isGone(3_600_000), false);
});

void test("a new connection starts afresh", () => {
  const pulse = new Pulse();
  pulse.opened();
  pulse.beat(0, true);
  pulse.opened();
  assert.equal(pulse.isGone(3_600_000), false);
});
