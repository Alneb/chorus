import assert from "node:assert/strict";
import { test } from "node:test";
import { cookieFile } from "./cookies.ts";

const AT = 1_000_000;
const TOLD = ".youtube.com\tTRUE\t/\tTRUE\t31537000\tSID\ta=b\n.youtube.com\tTRUE\t/\tTRUE\t31537000\tPREF\tf6=4\n";

void test("a request's cookies are taken as the browser's tools copy them", () => {
  for (const pasted of [
    "SID=a=b; PREF=f6=4",
    "Cookie: SID=a=b; PREF=f6=4\n",
    "curl 'https://www.youtube.com/' \\\n  -H 'accept: */*' \\\n  -b 'SID=a=b; PREF=f6=4' \\\n  -H 'x: y'",
    "curl 'https://www.youtube.com/' -H 'Cookie: SID=a=b; PREF=f6=4' --compressed",
    'curl ^"https://www.youtube.com/^" ^\n  -b ^"SID=a=b; PREF=f6=4^" ^\n  -H ^"x: y^"',
  ]) assert.equal(cookieFile(pasted, AT), TOLD, pasted);
});

void test("a cookies.txt stays as it is, and its tabs may have become spaces", () => {
  assert.equal(cookieFile("# Netscape\n.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tx", AT), "# Netscape\n.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tx\n");
  assert.equal(cookieFile(".youtube.com  TRUE  /  TRUE  0  SID  x", AT), ".youtube.com\tTRUE\t/\tTRUE\t0\tSID\tx\n");
});

void test("what holds no sign-in isn't taken", () => {
  for (const pasted of ["", "hello", "PREF=f6=4; YSC=x", "curl 'https://www.youtube.com/' -H 'accept: */*'"]) assert.equal(cookieFile(pasted, AT), undefined, pasted);
});
