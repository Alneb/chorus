import assert from "node:assert/strict";
import { test } from "node:test";
import { answered, broken, serviceTrouble, unreached } from "./trouble.ts";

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
