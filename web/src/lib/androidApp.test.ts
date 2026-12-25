import assert from "node:assert/strict";
import { test } from "node:test";
import { takesAndroidApp } from "./androidApp.ts";

void test("only a browser on Android 8 or newer is told of the app for it", () => {
  assert.ok(takesAndroidApp("Mozilla/5.0 (Android 16; Mobile; rv:161.0) Gecko/161.0 Firefox/161.0"));
  assert.ok(takesAndroidApp("Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 Chrome/140.0.0.0 Mobile Safari/537.36"));
  assert.ok(!takesAndroidApp("Mozilla/5.0 (Linux; Android 7.0; SM-G930F) AppleWebKit/537.36 Chrome/119.0.0.0"));
  assert.ok(!takesAndroidApp("Mozilla/5.0 (X11; Linux x86_64; rv:161.0) Gecko/20100101 Firefox/161.0"));
  assert.ok(!takesAndroidApp("Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) Safari/604.1"));
});
