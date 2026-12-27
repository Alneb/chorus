import assert from "node:assert/strict";
import { test } from "node:test";
import { answered, broken, lost, serviceTrouble, unanswered, unreached } from "./trouble.ts";

const answer = (status: number, headers: Record<string, string> = {}): string => answered({ status, headers: new Headers(headers) });

void test("no network, no server and a page in its place are told apart", () => {
  assert.equal(unreached(false), "This device has no network.");
  assert.equal(unreached(true), "chorus can't be reached.");
  assert.match(answer(502, { "content-type": "text/html" }), /only the proxy/);
  assert.match(answer(401, { "content-type": "text/html; charset=utf-8" }), /login page/);
  assert.match(broken(new SyntaxError("Unexpected token '<'")), /login page/);
  assert.equal(answer(500), "chorus answered 500.");
});

void test("a limit says how long", () => {
  assert.equal(answer(429, { "retry-after": "30" }), "Too many requests from here at once. Try again in 30 s.");
  assert.equal(answer(429, { "content-type": "text/html" }), "Too many requests from here at once. Try again in a moment.");
});

void test("a service's trouble is the server's sentence", () => {
  assert.equal(serviceTrouble("YouTube", "the server gets no answer from YouTube"), "The server gets no answer from YouTube.");
  assert.equal(serviceTrouble("Bandcamp", null), "Bandcamp didn’t answer.");
});

void test("a song nobody has is told from one nobody could say anything of", () => {
  const refused = unanswered("YouTube refuses this server; chorus asks it again in 2 min");
  assert.equal(refused, "YouTube refuses this server; chorus asks it again in 2 min.");
  assert.match(unanswered(null), /didn’t answer in time/);
  assert.equal(lost(3, 3, undefined), "None of its songs could be found.");
  assert.equal(lost(3, 3, refused), refused);
  assert.equal(lost(1, 3, undefined), "1 song of it couldn’t be found.");
  assert.equal(lost(2, 3, refused), `2 songs of it couldn’t be found: ${refused}`);
});

void test("what chorus itself throws says why; what fetch throws is no answer", () => {
  assert.equal(broken(new Error("The browser didn't let chorus copy it.")), "The browser didn't let chorus copy it.");
  assert.notEqual(broken(new TypeError("Failed to fetch")), "Failed to fetch");
  assert.equal(broken(new TypeError("x is undefined")), "Something went wrong in chorus.", "the network has no part in it");
  assert.notEqual(broken(new DOMException("The operation was aborted.", "AbortError")), "The operation was aborted.");
});
