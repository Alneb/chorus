import assert from "node:assert/strict";
import { test } from "node:test";
import { isWrong, keyWords, pinWords, wrongWords } from "./gate.ts";

void test("a refused proof is named, and a wait is told in minutes", () => {
  assert.equal(wrongWords({ kind: "refused" }, "password", "auth"), "Wrong name or password");
  assert.equal(wrongWords({ kind: "refused" }, "code", "auth"), "Wrong code");
  assert.equal(wrongWords({ kind: "too_many", seconds: 290 }, "code", "auth"), "Too many tries. Wait 5 min.");
  assert.equal(wrongWords({ kind: "too_many", seconds: null }, "code", "auth"), "Too many tries. Wait a little.");
  assert.equal(wrongWords({ kind: "unreachable" }, "code", "auth.example.org"), "auth.example.org doesn’t answer.");
  assert.equal(wrongWords({ kind: "cancelled" }, "key", "auth"), undefined);
});

void test("the key says what it waits for, and how many PINs are left", () => {
  assert.equal(keyWords(undefined), "Plug in your key");
  assert.equal(keyWords({ kind: "touch" }), "Touch your key");
  assert.equal(pinWords({ kind: "pin", wrong: false, left: null }), undefined);
  assert.equal(pinWords({ kind: "pin", wrong: true, left: 1 }), "Wrong PIN. 1 try left");
  assert.equal(pinWords({ kind: "pin", wrong: true, left: 2 }), "Wrong PIN. 2 tries left");
  assert.equal(pinWords({ kind: "touch" }), undefined);
});

void test("only the core's own answers are read as such", () => {
  assert.ok(isWrong({ kind: "refused" }));
  assert.ok(!isWrong("refused") && !isWrong(null) && !isWrong(new Error("x")));
});
