// Every page in a real browser, wide and on a phone's screen: it opens, says no trouble, and nothing sticks out at its side.
// With CHORUS_E2E_PICTURES each leaves its picture in CHORUS_E2E_SHOTS. Started by run.sh, as flows.test.ts.
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { after, before, test } from "node:test";
import { chromium, type Browser, type Page } from "playwright";

const URL = process.env["CHORUS_E2E_URL"] ?? "http://127.0.0.1:4610";
const SHOTS = process.env["CHORUS_E2E_SHOTS"] ?? "e2e/shots";
const PICTURES = process.env["CHORUS_E2E_PICTURES"] !== undefined;
const SCREENS = {
  desk: { viewport: { width: 1400, height: 900 } },
  tablet: { viewport: { width: 820, height: 1180 } },
  phone: { viewport: { width: 360, height: 780 }, isMobile: true, hasTouch: true },
};
const PLAIN = [
  "/", "/search", "/albums", "/artists", "/songs", "/loved", "/history", "/playlists", "/now", "/now/more", "/settings", "/marks", "/links", "/stats",
  "/map", "/learned", "/recap", "/genres", "/composers", "/server", "/tidy", "/downloads", "/device", "/wanted", "/bandcamp", "/pair", "/nowhere",
];

let browser: Browser;
before(async () => {
  browser = await chromium.launch();
});
after(async () => {
  await browser.close();
});

/** The first of `kind` on the server. */
async function first(page: Page, kind: "albums" | "artists"): Promise<string> {
  const answer = await page.context().request.get(`/api/library/${kind}?limit=1`);
  // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the test names the shape
  const body: { items: { id: string }[] } = await answer.json();
  return body.items[0]?.id ?? "";
}

/** The addresses the tabs of the page at `path` lead to. */
async function tabs(page: Page, path: string): Promise<string[]> {
  const all = await page.locator(`main a[href^="${path}/"]`).evaluateAll((links) => links.map((a) => a.getAttribute("href") ?? ""));
  return [...new Set(all)];
}

/** What is wrong with the page that is open; empty when nothing is. */
async function faults(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const wide = document.documentElement.clientWidth;
    const found: string[] = [];
    if (document.documentElement.scrollWidth > wide) found.push(`it is ${document.documentElement.scrollWidth} wide on a screen of ${wide}`);
    for (const e of document.querySelectorAll("button, a, input, select, h1, h2")) {
      const { left, right, width, height } = e.getBoundingClientRect();
      const name = `${e.tagName.toLowerCase()} “${(e.getAttribute("aria-label") ?? e.textContent).trim().slice(0, 40)}”`;
      // A shelf scrolls sideways, and what only a screen reader meets is a dot.
      const scrolls = (of: Element | null): boolean => of !== null && (/(auto|scroll|hidden|clip)/.test(getComputedStyle(of).overflowX) || scrolls(of.parentElement));
      if (width > 2 && height > 2 && (left < -1 || right > wide + 1) && !scrolls(e.parentElement)) found.push(`${name} sticks out`);
    }
    for (const e of document.querySelectorAll(".failed")) found.push(`it says “${(e.textContent).trim().slice(0, 90)}”`);
    for (const h of document.querySelectorAll("main h1")) if (h.scrollWidth > h.clientWidth + 1) found.push(`its title “${h.textContent}” is cut short`);
    for (const c of document.querySelectorAll("main li .cover")) if (c.clientWidth > innerWidth / 2) found.push(`a cover in a list is ${String(c.clientWidth)} px wide`);
    if (/undefined|\[object|NaN/.test(document.body.innerText)) found.push(`it says “${/.{0,30}(undefined|\[object|NaN).{0,30}/.exec(document.body.innerText)?.[0] ?? ""}”`);
    return found;
  });
}

for (const [screen, size] of Object.entries(SCREENS)) {
  void test(`every page is whole on a ${screen}`, async () => {
    const context = await browser.newContext({ ...size, baseURL: URL });
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    const wrong: string[] = [];
    let at = "/";
    page.on("pageerror", (e) => wrong.push(`${at}: ${String(e)}`));
    try {
      await page.goto("/");
      await page.locator("input:not([type=password])").first().fill("tester");
      await page.locator("input[type=password]").fill("tester-password");
      await page.keyboard.press("Enter");
      await page.getByRole("navigation", { name: "Places" }).waitFor();
      const paths = [...PLAIN, `/album/${await first(page, "albums")}`, `/artist/${await first(page, "artists")}`];
      if (PICTURES) await mkdir(SHOTS, { recursive: true });
      // The list grows while it is walked: a page with tabs adds them.
      for (const path of paths) {
        at = path;
        await page.goto(at);
        await page.locator("main").waitFor();
        await page.waitForLoadState("networkidle").catch(() => undefined);
        await page.waitForTimeout(150);
        for (const f of await faults(page)) wrong.push(`${at}: ${f}`);
        if (at === "/songs") {
          const rows = await page.locator(".song-row").evaluateAll((all) => all.map((r) => r.textContent.replace(/^\s*\d+/, "").trim()));
          assert.ok(rows.length > 0, "the songs page lists no song");
          if (new Set(rows).size !== rows.length) wrong.push(`${at}: a song is listed twice`);
        }
        if (["/settings", "/server", "/tidy"].includes(at)) paths.push(...await tabs(page, at));
        if (PICTURES) await page.screenshot({ path: `${SHOTS}/${screen}${at.replaceAll("/", "-")}.png` });
      }
      assert.deepEqual(wrong, []);
    } finally {
      await context.close();
    }
  });
}
