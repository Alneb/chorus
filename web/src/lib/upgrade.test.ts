import assert from "node:assert/strict";
import { test } from "node:test";
import { isOther } from "./upgrade.ts";

const page = (src: string): string => `<head><script type="module" crossorigin src="${src}"></script></head>`;

void test("the same script is the same version", () => {
  assert.equal(isOther(page("/assets/index-a1.js"), ["/assets/index-a1.js"]), false);
});

void test("another script is another version", () => {
  assert.equal(isOther(page("/assets/index-b2.js"), ["/assets/index-a1.js"]), true);
});

void test("a page without a script, as a proxy's sign-in, says nothing", () => {
  assert.equal(isOther("<form>Sign in</form>", ["/assets/index-a1.js"]), false);
});
