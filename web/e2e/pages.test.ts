// Every page in a real browser, wide and on a phone's screen: it opens, says no trouble, and nothing sticks out at its side.
// With CHORUS_E2E_PICTURES each leaves its picture in CHORUS_E2E_SHOTS. Started by run.sh, as flows.test.ts.
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { after, before, test } from "node:test";
import { chromium, type APIResponse, type Browser, type Page } from "playwright";
import { everyKind, listed, type Known } from "./downloads.ts";
import { told } from "./told.ts";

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
  "/map", "/learned", "/recap", "/wrapped", "/genres", "/composers", "/server", "/tidy", "/downloads", "/device", "/wanted", "/pair", "/nowhere",
];

interface Song {
  recording: string;
  title: string;
  artist: string;
  album: string;
}

let browser: Browser;
before(async () => {
  browser = await chromium.launch();
  const context = await browser.newContext({ baseURL: URL, storageState: told(URL) });
  const page = await context.newPage();
  await signIn(page);
  await live(page);
  await context.close();
});
after(async () => {
  await browser.close();
});

async function signIn(page: Page): Promise<void> {
  await page.goto("/");
  await page.locator("input:not([type=password])").first().fill("tester");
  await page.locator("input[type=password]").fill("tester-password");
  await page.keyboard.press("Enter");
  await page.getByRole("navigation", { name: "Places" }).waitFor();
}

/** A library somebody lives in: every song loved or rated, played for months here and elsewhere, playlists with long names. */
async function live(page: Page): Promise<void> {
  const { request } = page.context();
  const sent = { headers: { Origin: URL } };
  const ok = async (answer: Promise<APIResponse>): Promise<APIResponse> => {
    const got = await answer;
    assert.ok(got.ok(), `${got.url()}: ${String(got.status())} ${await got.text()}`);
    return got;
  };
  // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the test names the shape
  const { items }: { items: Song[] } = await (await ok(request.get("/api/library/tracks?limit=50"))).json();
  for (const [i, t] of items.entries()) {
    if (i % 2 === 0) await ok(request.put(`/api/likes/${t.recording}`, { ...sent, data: { feeling: "love" } }));
    else await ok(request.put(`/api/ratings/recording/${t.recording}`, { ...sent, data: { stars: (i % 5) + 1 } }));
  }
  const elsewhere = [...items, { title: "A Song Nobody Here Has, With a Rather Long Title", artist: "Somebody Elsewhere", album: "Not Here" }];
  const now = Math.floor(Date.now() / 1000);
  const listens = Array.from({ length: 400 }, (_, i) => elsewhere[(i * 7) % elsewhere.length]).map((t, i) => ({
    listened_at: now - 3600 - i * 40_000,
    track_metadata: { track_name: t?.title, artist_name: t?.artist, release_name: t?.album },
  }));
  const file = { name: "listens.jsonl", mimeType: "application/json", buffer: Buffer.from(listens.map((l) => JSON.stringify(l)).join("\n")) };
  await ok(request.post("/api/imports?format=listenbrainz", { ...sent, multipart: { file } }));
  for (const name of ["Morning", "A Playlist With a Name So Long That It Needs Two Lines Even on a Desk, or an Ellipsis", "Straßenverkehrsordnungswidrigkeitenverfahren"]) {
    // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the test names the shape
    const { id }: { id: string } = await (await ok(request.post("/api/playlists", { ...sent, data: { name } }))).json();
    await ok(request.post(`/api/playlists/${id}/entries`, { ...sent, data: { recordings: items.map((t) => t.recording) } }));
  }
}

/** The pages of single things: every album and artist, and of songs and playlists the first few. */
async function things(page: Page): Promise<string[]> {
  const of = async (at: string, few?: number): Promise<{ id: string; recording?: string }[]> => {
    // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the test names the shape
    const body: Record<string, { id: string }[]> = await (await page.context().request.get(at)).json();
    return (body["items"] ?? body["playlists"] ?? []).slice(0, few);
  };
  return [
    ...(await of("/api/library/albums?limit=50")).map((a) => `/album/${a.id}`),
    ...(await of("/api/library/artists?limit=50")).map((a) => `/artist/${a.id}`),
    ...(await of("/api/library/tracks?limit=50", 2)).map((t) => `/song/${t.recording ?? ""}`),
    ...(await of("/api/playlists", 5)).map((p) => `/playlist/${p.id}`),
  ];
}

/** The addresses the tabs of the page at `path` lead to. */
async function tabs(page: Page, path: string): Promise<string[]> {
  const all = await page.locator(`main a[href^="${path}/"]`).evaluateAll((links) => links.map((a) => a.getAttribute("href") ?? ""));
  return [...new Set(all)];
}

/** What is wrong with what is open over the page: it must be wholly on the screen, none of its words cut. */
async function over(page: Page): Promise<string[]> {
  return page.locator("[role=menu]:visible, [role=dialog]:visible, dialog[open]").evaluateAll((all) => all.flatMap((e) => {
    const { left, right, top, bottom } = e.getBoundingClientRect();
    const out = left < -1 || top < -1 || right > innerWidth + 1 || bottom > innerHeight + 1;
    const cut = [...e.querySelectorAll("[role=menuitem], h2, button")].filter((i) => i.scrollWidth > i.clientWidth + 1).map((i) => `“${i.textContent.trim()}” is cut short`);
    return out ? ["it goes over the edge of the screen", ...cut] : cut;
  }));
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
    for (const c of document.querySelectorAll("main li .cover")) if (c.clientWidth > (c.closest(".settings") === null ? innerWidth / 2 : 120)) found.push(`a cover in a list is ${String(c.clientWidth)} px wide`);
    if (/undefined|\[object|NaN/.test(document.body.innerText)) found.push(`it says “${/.{0,30}(undefined|\[object|NaN).{0,30}/.exec(document.body.innerText)?.[0] ?? ""}”`);
    return found;
  });
}

for (const [screen, size] of Object.entries(SCREENS)) {
  void test(`every page is whole on a ${screen}`, async () => {
    const context = await browser.newContext({ ...size, baseURL: URL, storageState: told(URL) });
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    const wrong: string[] = [];
    let at = "/";
    page.on("pageerror", (e) => wrong.push(`${at}: ${String(e)}`));
    try {
      await signIn(page);
      const paths = [...PLAIN, ...await things(page)];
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

// One waiting download's cover filled the whole page (2026-12-26): no test had a download on the list.
for (const [screen, size] of Object.entries(SCREENS)) {
  void test(`covers in the lists of downloads are small on a ${screen}`, async () => {
    const context = await browser.newContext({ ...size, baseURL: URL, storageState: told(URL) });
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    try {
      await signIn(page);
      // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the test names the shape
      const { items }: { items: Known[] } = await (await page.context().request.get("/api/library/tracks?limit=50")).json();
      const rows = everyKind(items);
      await listed(page, () => rows);
      await page.goto("/downloads");
      await page.getByRole("heading", { name: /^Waiting/ }).waitFor();
      await page.getByRole("button", { name: "Show their files" }).click();
      for (let closed = page.locator("main [aria-expanded=false].more"); await closed.count() > 0;) await closed.first().click();
      const widths = await page.locator("main li .cover").evaluateAll((all) => all.map((c) => c.clientWidth));
      assert.ok(widths.length >= 4, `a waiting, a filed, a failed and a finished one each have a cover: ${String(widths.length)}`);
      assert.ok(widths.every((w) => w >= 20 && w <= 120), `covers in rows are ${widths.join(", ")} px wide`);
      assert.deepEqual(await faults(page), []);
      if (PICTURES) await page.screenshot({ path: `${SHOTS}/downloads-${screen}.png`, fullPage: true });
    } finally {
      await context.close();
    }
  });
}

for (const [screen, size] of Object.entries(SCREENS)) {
  void test(`what opens over a page, and the player with a song in it, are whole on a ${screen}`, async () => {
    const context = await browser.newContext({ ...size, baseURL: URL, storageState: told(URL) });
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    const wrong: string[] = [];
    let at = "/";
    page.on("pageerror", (e) => wrong.push(`${at}: ${String(e)}`));
    const look = async (name: string, theme = "dark"): Promise<void> => {
      await page.waitForTimeout(350);
      for (const f of [...await faults(page), ...await over(page)]) wrong.push(`${at}, ${name}: ${f}`);
      if (PICTURES) await page.screenshot({ path: `${SHOTS}/over-${screen}-${theme}${at.replaceAll("/", "-").slice(0, 14)}-${name.replaceAll(/\W+/g, "-").slice(0, 40)}.png` });
    };
    try {
      await signIn(page);
      if (PICTURES) await mkdir(SHOTS, { recursive: true });
      const one = await things(page);
      const paths = ["/", "/songs", "/albums", "/playlists", "/history", ...["album", "artist", "song", "playlist"].map((kind) => one.find((p) => p.startsWith(`/${kind}/`)) ?? "")];
      for (const path of paths) {
        at = path;
        await page.goto(at);
        await page.waitForLoadState("networkidle").catch(() => undefined);
        const names = await page.locator("main [aria-haspopup=menu]:visible").evaluateAll((all) => all.map((b) => b.getAttribute("aria-label") ?? b.textContent.trim()));
        for (const name of [...new Map(names.map((n) => [n.split(" ")[0], n])).values()]) {
          await page.locator("main").getByRole("button", { name, exact: true }).first().click();
          await look(name);
          await page.keyboard.press("Escape");
          await page.waitForTimeout(250);
        }
      }
      at = "/songs";
      await page.goto(at);
      for (const item of ["Add to a playlist", "Details", "Edit"]) {
        await page.locator("main").getByRole("button", { name: /^More about/ }).nth(1).click();
        const it = page.getByRole("menuitem", { name: item }).first();
        if (await it.count() > 0) {
          await it.click();
          await look(item);
        }
        await page.goto(at);
      }
      await page.getByRole("button", { name: /^More about/ }).first().waitFor();
      for (const key of ["?", "Control+k"]) {
        await page.keyboard.press(key);
        await look(key === "?" ? "keys" : "palette");
        await page.keyboard.press("Escape");
      }
      await page.goto("/playlists");
      await page.locator("main").getByRole("link", { name: "Morning" }).click();
      await page.locator("main").getByRole("button", { name: "Play", exact: true }).first().click();
      await page.waitForTimeout(1500);
      for (const theme of ["dark", "light"]) {
        at = "/playlist";
        await page.evaluate((t) => { document.documentElement.dataset["theme"] = t; }, theme);
        await look("playing", theme);
      }
      await page.evaluate(() => { history.pushState({}, "", "/now"); dispatchEvent(new PopStateEvent("popstate")); });
      at = "/now";
      for (const theme of ["light", "dark"]) {
        await page.evaluate((t) => { document.documentElement.dataset["theme"] = t; }, theme);
        await look("player", theme);
      }
      if (screen === "phone") assert.match(await page.getByRole("region", { name: "Now playing" }).innerText(), /from the playlist\s+Morning/i);
      await page.goto("/now/more");
      at = "/now/more";
      await page.getByText("Next from Morning").first().waitFor();
      await look("queue");
      assert.deepEqual(wrong, []);
    } finally {
      await context.close();
    }
  });
}
