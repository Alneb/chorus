// The pairing page's words. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { agoWords, isWhole, kindWords, leftClock, placeWords, refusalWords, shapeCode } from "./pairing.ts";

void test("a typed code takes the device's shape", () => {
  assert.equal(shapeCode("bcdfghjk"), "BCDF-GHJK");
  assert.equal(shapeCode("bcdf ghjk"), "BCDF-GHJK");
  assert.equal(shapeCode("BCDF-GHJK"), "BCDF-GHJK");
  // Half typed: no dash yet; a fifth letter brings it.
  assert.equal(shapeCode("bcd"), "BCD");
  assert.equal(shapeCode("bcdf"), "BCDF");
  assert.equal(shapeCode("bcdfg"), "BCDF-G");
  // Letters outside the alphabet (vowels, digits) and extra letters drop.
  assert.equal(shapeCode("ab1cdfghjkl"), "BCDF-GHJK");
});

void test("only eight letters of the alphabet make a code to look up", () => {
  assert.ok(isWhole("bcdf-ghjk"));
  assert.ok(!isWhole("bcdf-ghj"));
  assert.ok(!isWhole("aeio-uaei"));
});

void test("every kind of device has words", () => {
  assert.equal(kindWords("chorus_app"), "the chorus app");
  assert.equal(kindWords("subsonic_app"), "a Subsonic music app");
});

void test("ages and the time left read as people say them", () => {
  assert.equal(agoWords(3), "just now");
  assert.equal(agoWords(40), "40 seconds ago");
  assert.equal(agoWords(70), "70 seconds ago");
  assert.equal(agoWords(95), "2 minutes ago");
  assert.equal(agoWords(60 * 7), "7 minutes ago");
  assert.equal(leftClock(545), "9:05");
  assert.equal(leftClock(-3), "0:00");
});

void test("the address says whose network it is", () => {
  assert.equal(placeWords("127.0.0.1"), "this computer (127.0.0.1)");
  assert.equal(placeWords("::1"), "this computer (::1)");
  assert.equal(placeWords("::ffff:192.168.1.20"), "your own network (192.168.1.20)");
  assert.equal(placeWords("10.0.0.5"), "your own network (10.0.0.5)");
  assert.equal(placeWords("172.20.1.1"), "your own network (172.20.1.1)");
  assert.equal(placeWords("172.32.1.1"), "the internet address 172.32.1.1");
  assert.equal(placeWords("fd12::3"), "your own network (fd12::3)");
  assert.equal(placeWords("81.2.69.160"), "the internet address 81.2.69.160");
  assert.equal(placeWords(null), "an address the server could not see");
});

void test("each refusal says what to do", () => {
  assert.match(refusalWords(404, "unknown code"), /No device is waiting/);
  assert.match(refusalWords(409, ""), /already approved or denied/);
  assert.match(refusalWords(429, "too many wrong codes; wait 10 minutes and check the code on the device"), /Wait ten minutes/);
  assert.match(refusalWords(429, undefined), /Your code is fine: try again in a minute/, "a gateway's limit, not a wrong code");
  assert.match(refusalWords(401, ""), /sign in again/);
  assert.equal(refusalWords(500, "the database is locked"), "the database is locked");
  assert.equal(refusalWords(502, ""), "chorus answered 502.");
});
