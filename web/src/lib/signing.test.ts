import assert from "node:assert/strict";
import { test } from "node:test";
import { headerLines, wayAfterGate, waysIn } from "./signing.ts";

void test("the login people know comes first: the browser, or the server's own name and password", () => {
  const kinds = (o: Parameters<typeof waysIn>[0]): string[] => waysIn(o).map((w) => w.kind);
  assert.deepEqual(kinds({ password: false, pairing: true, idp: "auth.example.org" }), ["browser", "code", "key"]);
  assert.deepEqual(kinds({ password: true, pairing: true, idp: null }), ["password", "browser", "code", "key"]);
  assert.equal(waysIn({ password: false, pairing: true, idp: "auth.example.org" })[0]?.by, "idp");
  assert.equal(waysIn({ password: false, pairing: true, idp: null })[0]?.by, "pair", "without an identity provider the server's page does it");
});

void test("a sign-in at the login page in front is enough, but where chorus has passwords of its own", () => {
  assert.equal(wayAfterGate({ password: false, pairing: true, idp: null })?.by, "here");
  assert.equal(wayAfterGate({ password: true, pairing: true, idp: null }), undefined);
  assert.equal(wayAfterGate({ password: false, pairing: false, idp: null }), undefined);
});

void test("headers go one to a line, however they were pasted", () => {
  assert.equal(headerLines([]), null);
  assert.equal(headerLines([{ name: " ", value: "" }]), null);
  assert.equal(headerLines([{ name: "X-A:", value: " 1 " }, { name: "", value: "X-B: 2" }, { name: "X-C: 3", value: "" }]), "X-A: 1\nX-B: 2\nX-C: 3");
});
