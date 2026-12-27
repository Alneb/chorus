// The web's main flows, clicked through in a real browser. Started by run.sh, which makes the library:
// The Testers' First Light (Morning, Noon, Evening, Midnight) and Second Wind (Gust, Calm), Ana
// Sample's Lo fi (Tape) and Slow (Drift, seven minutes, and Shore). A flow that fails leaves a picture in CHORUS_E2E_SHOTS.
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { after, before, test } from "node:test";
import { chromium, type Browser, type BrowserContext, type Page, type WebSocketRoute } from "playwright";
import { listed, row as asked, type Known, type Row } from "./downloads.ts";
import { told } from "./told.ts";

const URL = process.env["CHORUS_E2E_URL"] ?? "http://127.0.0.1:4610";
const SHOTS = process.env["CHORUS_E2E_SHOTS"] ?? "e2e/shots";
const DESK = { viewport: { width: 1400, height: 900 } };
const PHONE = { viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true };

interface Queue { entries: { id: number; track: string }[]; current: number | null }
interface Album { id: string; name: string }
interface Track { id: string; title: string }

let browser: Browser;
before(async () => {
  browser = await chromium.launch({ args: ["--autoplay-policy=no-user-gesture-required"] });
});
after(async () => {
  await browser.close();
});

/** A page signed in, whose every uncaught error fails the flow. */
async function flow(name: string, on: typeof DESK | typeof PHONE, steps: (page: Page, context: BrowserContext) => Promise<void>, who = "tester"): Promise<void> {
  const context = await browser.newContext({ ...on, baseURL: URL, storageState: told(URL) });
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  try {
    await page.goto("/");
    await page.locator("input:not([type=password])").first().fill(who);
    await page.locator("input[type=password]").fill(`${who}-password`);
    await page.keyboard.press("Enter");
    await page.getByRole("navigation", { name: "Places" }).waitFor();
    await steps(page, context);
    assert.deepEqual(errors, []);
  } catch (e) {
    await mkdir(SHOTS, { recursive: true });
    await page.screenshot({ path: `${SHOTS}/${name.replaceAll(" ", "-")}.png` });
    throw e;
  } finally {
    await context.close();
  }
}

/** The server's answer, asked as the page. */
async function ask<T>(page: Page, path: string): Promise<T> {
  const answer = await page.context().request.get(path);
  assert.equal(answer.status(), 200, path);
  // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the caller names the shape
  const body: T = await answer.json();
  return body;
}

async function albums(page: Page): Promise<Map<string, string>> {
  const { items } = await ask<{ items: Album[] }>(page, "/api/library/albums?limit=50");
  return new Map(items.map((a) => [a.name, a.id]));
}

async function openAlbum(page: Page, name: string): Promise<string> {
  const id = (await albums(page)).get(name);
  assert.ok(id !== undefined, `${name} was scanned`);
  await page.goto(`/album/${id}`);
  await page.locator(".song-row").first().waitFor();
  return id;
}

/** The queue as titles, the playing one marked; asked until it is as told. */
async function queueIs(page: Page, want: readonly string[]): Promise<void> {
  let got: string[] = [];
  for (let i = 0; i < 40; i++) {
    const q = await ask<Queue>(page, "/api/queue");
    got = await Promise.all(q.entries.map(async (e) => {
      const t = await ask<Track>(page, `/api/library/tracks/${e.track}`);
      return e.id === q.current ? `> ${t.title}` : t.title;
    }));
    if (JSON.stringify(got) === JSON.stringify(want)) return;
    await page.waitForTimeout(250);
  }
  assert.deepEqual(got, want);
}

const sounds = (page: Page): Promise<void> => page.getByRole("button", { name: "Pause" }).first().waitFor();
/** The song in the list of those that aren't here, below the album's own. */
const missing = (page: Page, title: string) => page.locator(".song-row", { hasText: title }).last();
const row = (page: Page, title: string) => page.locator(".song-row", { hasText: title }).first();

void test("an album plays whole from a song in its middle, and goes on", () =>
  flow("middle", DESK, async (page) => {
    await openAlbum(page, "First Light");
    await row(page, "Evening").dblclick({ position: { x: 400, y: 8 } });
    await sounds(page);
    await queueIs(page, ["Morning", "Noon", "> Evening", "Midnight"]);
    await page.getByRole("button", { name: "Next", exact: true }).first().click();
    await queueIs(page, ["Morning", "Noon", "Evening", "> Midnight"]);
    const panel = page.getByRole("complementary").last();
    // What came before lies over the queue, once it is asked for.
    assert.equal(await panel.getByText("Evening").count(), 0);
    await panel.getByRole("button", { name: "Show 3 previous songs" }).click();
    await panel.getByText("Evening").waitFor();
    if (process.env["CHORUS_E2E_PICTURES"] !== undefined) await page.screenshot({ path: `${SHOTS}/queue-before.png` });
    // Pressed, it goes back to that song, and what followed it comes again.
    await panel.getByText("Evening").click();
    await queueIs(page, ["Morning", "Noon", "> Evening", "Midnight"]);
    // The two above it stay its previous songs, though the album began at this one.
    await panel.getByText("Noon").waitFor();
    await page.getByRole("button", { name: "Next", exact: true }).first().click();
    await queueIs(page, ["Morning", "Noon", "Evening", "> Midnight"]);
    await page.getByRole("button", { name: "Previous", exact: true }).first().click();
    await queueIs(page, ["Morning", "Noon", "> Evening", "Midnight"]);
    // By keys alone: a song is picked, and taken out.
    await panel.getByRole("grid", { name: "Next songs" }).focus();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Delete");
    await queueIs(page, ["Morning", "Noon", "> Evening"]);
  }));

/** An album with a song that isn't here: "Noon" streams, and gets its place with the first wish for it
 *  (the place of "Calm", as no provider is asked here). */
async function withAStream(page: Page): Promise<void> {
  const { items } = await ask<{ items: Track[] }>(page, "/api/library/tracks?limit=50");
  const calm = items.find((t) => t.title === "Calm");
  assert.ok(calm !== undefined);
  await page.route("**/api/discover/album?*", async (route) => {
    const answer = await route.fetch();
    // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the album's page
    const body: { tracks: { title: string; play: object }[] } = await answer.json();
    for (const t of body.tracks) if (t.title === "Noon") t.play = { kind: "hit", id: "a-stream" };
    await route.fulfill({ response: answer, json: body });
  });
  await page.route("**/api/discover/materialise", (route) => route.fulfill({ json: { track: calm } }));
}

void test("a song that isn't here plays from its row, with the album around it", () =>
  flow("streamed", DESK, async (page) => {
    await withAStream(page);
    await openAlbum(page, "First Light");
    await page.getByText("3 of 4 songs here").waitFor();
    await missing(page, "Noon").dblclick({ position: { x: 600, y: 8 } });
    await sounds(page);
    await queueIs(page, ["Morning", "> Calm", "Evening", "Midnight"]);
  }));

/** Play `first` of `album` up to its end in a tab nobody looks at, where loading the next song ahead fails
 *  once: an element tells of that only once, and the music stopped there without a word (owner, 2026-12-22). */
async function goesOn(page: Page, album: string, first: string, want: readonly string[]): Promise<void> {
  await page.addInitScript(() => {
    const made: HTMLAudioElement[] = [];
    const Sound = window.Audio;
    window.Audio = new Proxy(Sound, { construct: () => { const a = new Sound(); made.push(a); return a; } });
    Object.defineProperty(document, "visibilityState", { get: () => "hidden" });
    window.addEventListener("to-the-end", () => { for (const a of made) if (!a.paused) a.currentTime = a.duration - 6; });
  });
  await openAlbum(page, album);
  if (want.includes("> Calm")) await page.getByText("3 of 4 songs here").waitFor();
  const asked = new Set<string>();
  let refused = 0;
  await page.route("**/stream/**", async (route) => {
    const { pathname } = new globalThis.URL(route.request().url());
    const again = asked.has(pathname) || asked.size === 0;
    asked.add(pathname);
    if (again) return route.continue();
    refused += 1;
    return route.fulfill({ status: 502, body: "" });
  });
  await row(page, first).dblclick({ position: { x: 600, y: 8 } });
  await sounds(page);
  const started = page.waitForRequest((r) => r.url().endsWith("/api/plays") && (r.postData() ?? "").includes('"started"') && refused > 0, { timeout: 20_000 });
  await page.waitForTimeout(1500);
  await page.evaluate(() => window.dispatchEvent(new Event("to-the-end")));
  await started;
  assert.equal(refused, 1, "loading it ahead failed once");
  await queueIs(page, want);
}

void test("after a long song in a hidden tab the next one comes, though loading it ahead failed", () =>
  flow("goes-on", DESK, (page) => goesOn(page, "Slow", "Drift", ["Drift", "> Shore"])));

void test("so does a next one that streams", () =>
  flow("goes-on-streamed", DESK, async (page) => {
    await withAStream(page);
    await goesOn(page, "First Light", "Morning", ["Morning", "> Calm", "Evening", "Midnight"]);
  }));

/** The connection died at a song's end, and the next one came 62 s later (2026-12-26). It is loaded: it plays, and the
 *  server hears of it once it answers. */
void test("the next song doesn't wait for a server that says nothing", () =>
  flow("silent-server", DESK, async (page) => {
    await page.addInitScript(() => {
      const made: HTMLAudioElement[] = [];
      const Sound = window.Audio;
      window.Audio = new Proxy(Sound, { construct: () => { const a = new Sound(); made.push(a); return a; } });
      // Taken by the element that plays, once it knows how long the song is.
      window.addEventListener("to-the-end", (e) => {
        const plays = made.find((a) => !a.paused && a.duration > 0);
        if (plays === undefined) return;
        plays.currentTime = plays.duration - 5;
        e.preventDefault();
      });
    });
    await openAlbum(page, "Slow");
    await row(page, "Drift").dblclick({ position: { x: 600, y: 8 } });
    await sounds(page);
    await queueIs(page, ["> Drift", "Shore"]);
    let silent = true;
    await page.route("**/api/queue", async (route) => {
      if (!silent) return route.continue();
      await new Promise((done) => setTimeout(done, 12_000));
      return route.abort();
    });
    await page.waitForFunction(() => !window.dispatchEvent(new Event("to-the-end", { cancelable: true })));
    const bar = page.getByRole("region", { name: "Player" });
    await bar.getByText("Shore").first().waitFor({ timeout: 10_000 });
    await sounds(page);
    silent = false;
    await page.waitForTimeout(12_000);
    await queueIs(page, ["Drift", "> Shore"]);
    assert.equal(await bar.getByText("Shore").count() > 0, true, "it plays on");
  }));

void test("on a phone a tap on a row plays it", () =>
  flow("phone", PHONE, async (page) => {
    await openAlbum(page, "Second Wind");
    await row(page, "Calm").tap({ position: { x: 150, y: 12 } });
    await queueIs(page, ["Gust", "> Calm"]);
    await withAStream(page);
    await openAlbum(page, "First Light");
    await missing(page, "Noon").tap({ position: { x: 150, y: 12 } });
    await queueIs(page, ["Morning", "> Calm", "Evening", "Midnight"]);
  }));

void test("a song's menu puts it next", () =>
  flow("next", DESK, async (page) => {
    await openAlbum(page, "Second Wind");
    await row(page, "Gust").dblclick({ position: { x: 400, y: 8 } });
    await queueIs(page, ["> Gust", "Calm"]);
    await openAlbum(page, "Lo fi");
    await row(page, "Tape").click({ button: "right", position: { x: 400, y: 8 } });
    await page.getByRole("menuitem", { name: "Play next" }).click();
    await queueIs(page, ["> Gust", "Tape", "Calm"]);
  }));

void test("a radio around a song starts with it", () =>
  flow("radio", DESK, async (page) => {
    await openAlbum(page, "Lo fi");
    await row(page, "Tape").click({ button: "right", position: { x: 400, y: 8 } });
    await page.getByRole("menuitem", { name: "Start radio" }).click();
    await sounds(page);
    const q = await ask<Queue>(page, "/api/queue");
    const first = await ask<Track>(page, `/api/library/tracks/${q.entries[0]?.track ?? ""}`);
    assert.equal(first.title, "Tape");
    assert.equal(q.entries[0]?.id, q.current);
    assert.equal(new Set(q.entries.map((e) => e.track)).size, q.entries.length, "no song twice");
    // Its bar is over what comes next, with its controls and its end.
    const bar = page.getByRole("region", { name: "Radio" });
    await bar.getByText("Tape").waitFor();
    await bar.getByRole("button", { name: "Radio controls" }).click();
    const wander = bar.getByRole("slider", { name: "How far it goes" });
    const heard = page.waitForResponse((r) => r.request().method() === "PUT" && r.url().endsWith("/api/radio"));
    await wander.fill("90");
    assert.equal((await heard).status(), 200);
    assert.equal((await ask<{ radio?: { controls: { wander: number } } }>(page, "/api/radio")).radio?.controls.wander, 90);
    await page.screenshot({ path: `${SHOTS}/radio-controls.png` });
    await bar.getByRole("button", { name: "Stop the radio" }).click();
    await bar.waitFor({ state: "detached" });
  }));

/** The owner's brother, 2026-12-26: the list changed under the hand, and the move was lost. */
void test("a song moved in a radio stays where it was put, whatever is skipped", () =>
  flow("radio-move", DESK, async (page) => {
    await openAlbum(page, "Lo fi");
    await row(page, "Tape").click({ button: "right", position: { x: 400, y: 8 } });
    await page.getByRole("menuitem", { name: "Start radio" }).click();
    await sounds(page);
    const toCome = async (): Promise<string[]> => {
      const q = await ask<Queue>(page, "/api/queue");
      return q.entries.slice(q.entries.findIndex((e) => e.id === q.current) + 1).map((e) => e.track);
    };
    const were = await toCome();
    assert.ok(were.length >= 4, `the radio has some songs to come: ${were.length}`);
    const to = Math.min(were.length, 6) - 1;
    const [moved = "", ...others] = were;
    const { title } = await ask<Track>(page, `/api/library/tracks/${moved}`);
    // With a mouse the row itself is dragged; its handle is for fingers and keys.
    const grip = page.getByRole("button", { name: `Move ${title}`, exact: true });
    const held = page.getByRole("grid", { name: "Next songs" }).getByRole("row").filter({ has: grip });
    await held.hover();
    const at = await held.boundingBox();
    assert.ok(at !== null);
    const [x, y] = [at.x + at.width / 2, at.y + at.height / 2];
    await page.mouse.move(x, y);
    await page.mouse.down();
    // A little under the middle of the row it goes behind.
    await page.mouse.move(x, y + at.height * to + 8, { steps: 12 });
    await page.mouse.up();
    const wanted = [...others.slice(0, to), moved, ...others.slice(to)];
    // The move's own way to the server, and the radio's look at it.
    await page.waitForTimeout(1500);
    assert.deepEqual((await toCome()).slice(0, to + 1), wanted.slice(0, to + 1));
    // A skip is a reason to choose others, but only behind the moved one.
    for (const left of [1, 2]) {
      await page.getByRole("button", { name: "Next", exact: true }).first().click();
      await page.waitForTimeout(1500);
      assert.deepEqual((await toCome()).slice(0, to + 1 - left), wanted.slice(left, to + 1), `after ${left} skipped`);
    }
    await page.screenshot({ path: `${SHOTS}/radio-moved.png` });
    const bar = page.getByRole("region", { name: "Radio" });
    await bar.getByRole("button", { name: "Radio controls" }).click();
    await bar.getByRole("button", { name: "Stop the radio" }).click();
  }));

void test("a radio nothing is near says so", () =>
  flow("radio-none", DESK, async (page) => {
    await page.route("**/api/radio", (route) =>
      route.request().method() === "POST" ? route.fulfill({ status: 404, json: { error: "not_found", message: "nothing near" } }) : route.continue());
    await openAlbum(page, "Lo fi");
    await row(page, "Tape").click({ button: "right", position: { x: 400, y: 8 } });
    await page.getByRole("menuitem", { name: "Start radio" }).click();
    await page.getByText("No radio: no other music like it was found.").waitFor();
  }));

void test("a song put on a playlist is taken back", () =>
  flow("undo", DESK, async (page) => {
    const made = await page.context().request.post("/api/playlists", { data: { name: "Undone" }, headers: { Origin: URL } });
    assert.equal(made.status(), 201);
    await openAlbum(page, "Lo fi");
    await row(page, "Tape").click({ button: "right", position: { x: 400, y: 8 } });
    await page.getByRole("menuitem", { name: "Add to a playlist" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Undone" }).click();
    const held = async (): Promise<number> => {
      const { playlists } = await ask<{ playlists: { name: string; entries: number }[] }>(page, "/api/playlists");
      return playlists.find((p) => p.name === "Undone")?.entries ?? -1;
    };
    await page.getByText("Added 1 song to Undone").waitFor();
    assert.equal(await held(), 1);
    await page.getByRole("button", { name: "Undo", exact: true }).click();
    for (let i = 0; i < 20 && (await held()) !== 0; i++) await page.waitForTimeout(200);
    assert.equal(await held(), 0);
  }));

void test("a playlist is made from a song's menu, and holds it", () =>
  flow("playlist from a song", DESK, async (page) => {
    await openAlbum(page, "Lo fi");
    await row(page, "Tape").click({ button: "right", position: { x: 400, y: 8 } });
    await page.getByRole("menuitem", { name: "Add to a playlist" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "New playlist…" }).click();
    await page.getByLabel("Name", { exact: true }).fill("From a song");
    await page.getByRole("button", { name: "Create with 1 song" }).click();
    await page.getByText("Added 1 song to From a song").waitFor();
    await page.goto("/playlists");
    await page.getByRole("main").getByText("From a song").first().click();
    await page.getByRole("heading", { level: 1, name: "From a song" }).waitFor();
    await row(page, "Tape").waitFor();
  }));

void test("a pinned playlist stands first, out of its folder too, until it is unpinned", () =>
  flow("playlist pinned", DESK, async (page) => {
    const make = async (path: string, data: object): Promise<string> => {
      const made = await page.context().request.post(path, { data, headers: { Origin: URL } });
      // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- what is read of it is checked by its use
      const body: { id: string } = await made.json();
      return body.id;
    };
    const folder = await make("/api/playlist-folders", { name: "Pin folder", parent: null });
    await make("/api/playlists", { name: "Zz last by name", folder });
    await make("/api/playlists", { name: "Aa first by name" });
    await page.goto("/playlists");
    const side = page.getByRole("navigation", { name: "Places" });
    const first = side.locator("a.list").first();
    const menu = async (does: string): Promise<void> => {
      await side.locator("a.list", { hasText: "Zz last by name" }).first().click({ button: "right" });
      await page.getByRole("menuitem", { name: does }).click();
    };
    await menu("Pin to the top");
    await first.getByText("Zz last by name").waitFor();
    await page.getByText("Pinned · ").first().waitFor();
    await page.getByRole("main").getByRole("button", { name: "Folders", exact: true }).click();
    await page.locator("main a", { hasText: "Zz last by name" }).first().waitFor();
    await page.getByRole("main").getByRole("button", { name: "Folders", exact: true }).click();
    await page.reload();
    await first.getByText("Zz last by name").waitFor();
    await menu("Unpin");
    await page.getByText("Pinned · ").waitFor({ state: "detached" });
  }));

void test("every playlist is in one list, and folders an import made are tidied", () =>
  flow("playlist folders", DESK, async (page) => {
    interface Lists { folders: { id: string; name: string }[]; playlists: { name: string; folder: string | null }[] }
    const make = async (at: string, data: object): Promise<string> => {
      const made = await page.context().request.post(at, { data, headers: { Origin: URL } });
      assert.equal(made.status(), 201);
      return /"id":"([^"]+)"/.exec(await made.text())?.[1] ?? "";
    };
    const top = await make("/api/playlist-folders", { name: "ListenBrainz_recommendations", parent: null });
    const week = await make("/api/playlist-folders", { name: "W26", parent: top });
    await make("/api/playlists", { name: "Of that week", folder: week });
    await page.goto("/playlists");
    const main = page.getByRole("main");
    await main.getByText("Of that week").waitFor();
    assert.equal(await main.getByText("ListenBrainz_recommendations").count(), 0);
    await main.getByRole("button", { name: "Folders", exact: true }).click();
    await main.getByText("ListenBrainz").first().waitFor();
    await main.getByRole("button", { name: "Tidy folders" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Tidy", exact: true }).click();
    await main.getByRole("button", { name: "Tidy folders" }).waitFor({ state: "detached" });
    const { folders, playlists } = await ask<Lists>(page, "/api/playlists");
    // "Pin folder" is the test's before.
    assert.deepEqual(folders.map((f) => f.name).filter((n) => n !== "Pin folder"), ["ListenBrainz"]);
    assert.equal(playlists.find((p) => p.name === "Of that week")?.folder, folders.find((f) => f.name === "ListenBrainz")?.id);
    await main.getByRole("button", { name: "Folders", exact: true }).click();
  }));

void test("the files to write tags into are picked by folder, artist or all of them", () =>
  flow("mass tags", DESK, async (page) => {
    const tags = page.getByRole("group", { name: "Tags of many songs" });
    const folders = async (): Promise<number> => await tags.getByRole("button", { name: /^Pick / }).count();
    await page.goto("/tidy/files");
    await tags.getByRole("button", { name: /^Pick / }).first().waitFor();
    assert.ok(await folders() > 0);
    // Into the first folder, and all of it.
    await tags.locator("button.open").first().click();
    await tags.getByText(/^Everything in /).waitFor();
    await tags.getByRole("button", { name: "Pick", exact: true }).click();
    await tags.getByRole("button", { name: "What chorus knows", pressed: true }).waitFor();
    await tags.getByRole("button", { name: "See what would change" }).click();
    await tags.getByRole("status").filter({ hasText: /would change|Nothing to write|Nothing can be written/ }).waitFor();
    await tags.getByRole("button", { name: "Close" }).click();
    await tags.getByRole("button", { name: "The same into all" }).click();
    await tags.getByLabel("Genre").fill("Test genre");
    await tags.getByRole("button", { name: "See what would change" }).click();
    await tags.getByRole("status").filter({ hasText: /would change|Nothing can be written/ }).waitFor();
    await tags.getByRole("button", { name: "Close" }).click();
    await tags.getByRole("button", { name: "Choose other files" }).click();
    await tags.getByRole("searchbox").fill("Testers");
    await tags.getByText("Artist, everything by them").first().waitFor();
    await tags.getByRole("button", { name: "Pick The Testers" }).click();
    await tags.getByText("Everything by The Testers").waitFor();
    await tags.getByRole("button", { name: "Each file its own" }).click();
    await tags.getByRole("table").waitFor();
  }));

void test("everything is shuffled of the part of the library that is listed", () =>
  flow("shuffle a part", DESK, async (page) => {
    await page.goto("/songs");
    // By its label, as people do: a click on the hidden button itself misses while the page still moves.
    await page.locator("label", { hasText: "On the server" }).click();
    await page.goto("/");
    const files = page.waitForResponse((r) => r.url().includes("/api/library/track-ids"));
    await page.getByRole("button", { name: "Shuffle what is on the server" }).click();
    assert.ok((await files).ok());
    await page.goto("/songs");
    await page.locator("label", { hasText: /^All$/ }).click();
    await page.goto("/");
    await page.getByRole("button", { name: "Shuffle everything" }).waitFor();
  }));

void test("an album's files are saved as one ZIP", () =>
  flow("files", DESK, async (page) => {
    await openAlbum(page, "Lo fi");
    await page.getByRole("main").getByRole("button", { name: "More about Lo fi" }).click();
    const [saved] = await Promise.all([page.waitForEvent("download"), page.getByRole("menuitem", { name: "Save its files (ZIP)" }).click()]);
    assert.match(saved.suggestedFilename(), /\.zip$/);
    assert.equal(await saved.failure(), null);
  }));

void test("rules fill a smart playlist, and change", () =>
  flow("smart playlist", DESK, async (page) => {
    await page.goto("/playlists");
    await page.getByRole("main").getByRole("button", { name: "New playlist" }).click();
    await page.getByText("New smart playlist…").click();
    await page.getByLabel("Name", { exact: true }).fill("Early");
    await page.getByRole("button", { name: "Create" }).click();
    const rules = page.getByRole("region", { name: "Rules" });
    await rules.getByLabel("What the rule asks about").selectOption({ label: "Year" });
    await rules.getByText("Fill in every rule").waitFor();
    await rules.getByLabel("Year, to").fill("2001");
    await rules.getByText("4 songs:").waitFor();
    await rules.getByRole("button", { name: "Save", exact: true }).click();
    await rules.waitFor({ state: "detached" });
    await row(page, "Midnight").waitFor();
    assert.equal(await row(page, "Gust").count(), 0);
    // Its rules come back as they were saved.
    await page.reload();
    await page.getByRole("button", { name: "Rules", exact: true }).click();
    assert.equal(await rules.getByLabel("Year, to").inputValue(), "2001");
  }));

interface Going { at: number; loud: number }

void test("a song runs into the next one, through the equalizer", () =>
  flow("crossfade", DESK, async (page) => {
    await page.addInitScript(() => {
      const made: HTMLAudioElement[] = [];
      const Real = window.Audio;
      window.Audio = class extends Real {
        constructor() {
          super();
          made.push(this);
        }
      };
      Object.assign(window, { going: () => made.filter((s) => !s.paused && !s.ended).map((s) => ({ at: s.currentTime, loud: s.volume })) });
    });
    const going = (): Promise<Going[]> => page.evaluate<Going[]>("going()");
    await page.goto("/settings/playing");
    await page.getByLabel("Fade between songs").selectOption({ label: "4 seconds" });
    await page.getByText("Equalizer and speed").click();
    await page.getByLabel("Equalizer").selectOption({ label: "More bass" });
    await openAlbum(page, "Second Wind");
    await row(page, "Gust").dblclick({ position: { x: 400, y: 8 } });
    await sounds(page);
    // Another album's song: those of one album join as they were recorded.
    await openAlbum(page, "Lo fi");
    await row(page, "Tape").click({ button: "right", position: { x: 400, y: 8 } });
    await page.getByRole("menuitem", { name: "Play next", exact: true }).click();
    await page.getByText("Plays next").waitFor();
    const bar = page.getByRole("region", { name: "Player" });
    await bar.getByRole("button", { name: "Play", exact: true }).click();
    await sounds(page);
    const line = bar.getByRole("slider", { name: "Position" });
    const box = await line.boundingBox();
    assert.ok(box !== null);
    await line.click({ position: { x: box.width * 0.8, y: box.height / 2 } });
    let both = await going();
    for (let i = 0; i < 150 && both.length < 2; i++) {
      await page.waitForTimeout(100);
      both = await going();
    }
    assert.equal(both.length, 2, "the next song starts over the end of this one");
    await bar.getByText("Tape").first().waitFor();
    await page.waitForTimeout(4500);
    const [alone, ...others] = await going();
    assert.equal(others.length, 0, "the old song is out");
    assert.ok(alone !== undefined && alone.at > 3 && alone.loud > 0.3, JSON.stringify(alone));
  }));

void test("the sleep timer pauses once its song is over", () =>
  flow("sleep timer", DESK, async (page) => {
    await openAlbum(page, "First Light");
    await row(page, "Morning").dblclick({ position: { x: 400, y: 8 } });
    const bar = page.getByRole("region", { name: "Player" });
    await bar.getByRole("button", { name: "Pause" }).waitFor();
    const menu = async (item: string): Promise<void> => {
      await bar.locator(".playing").click({ button: "right", position: { x: 40, y: 40 } });
      await page.getByRole("menuitem", { name: item }).click();
    };
    await menu("Sleep timer");
    await page.getByRole("menuitem", { name: "When this song ends" }).click();
    await bar.getByRole("button", { name: "Next", exact: true }).click();
    await bar.getByRole("button", { name: "Play", exact: true }).waitFor();
    await bar.getByText("Noon").first().waitFor();
  }));

void test("the words of a song are written, corrected and deleted by who listens", () =>
  flow("own words", DESK, async (page) => {
    await openAlbum(page, "Slow");
    await row(page, "Drift").dblclick({ position: { x: 400, y: 8 } });
    await sounds(page);
    const panel = page.getByRole("tabpanel");
    await page.getByRole("tab", { name: "Lyrics" }).click();
    await panel.getByText("No lyrics found for this song.").waitFor();
    await panel.getByRole("button", { name: "Write them yourself" }).click();
    const text = panel.getByRole("textbox", { name: "Your words for this song" });
    // Typed, not filled in: the player's keys (space, letters) must leave the text alone.
    await text.pressSequentially("[00:00.50]Drift on and on\n[06:30.00]till the shore");
    await panel.getByRole("button", { name: "Save", exact: true }).click();
    // Timed, it is followed; a click on a line goes there.
    await panel.getByRole("button", { name: "till the shore" }).waitFor();
    await sounds(page);
    await panel.getByRole("button", { name: "More about the lyrics" }).click();
    await page.getByRole("menuitem", { name: "Edit my words" }).click();
    // The times are out of the way until they are asked for.
    assert.equal(await text.inputValue(), "Drift on and on\ntill the shore");
    await panel.getByRole("button", { name: "Times" }).click();
    assert.equal(await text.inputValue(), "[00:00.500]Drift on and on\n[06:30.000]till the shore");
    await text.fill("Only words now\n消されて夜道を這う");
    await panel.getByRole("button", { name: "Save", exact: true }).click();
    await panel.getByText("Only words now").waitFor();
    await panel.getByText("Kesarete yomichi o hau").waitFor();
    // They are there the next time too.
    await page.reload();
    await page.getByRole("tab", { name: "Lyrics" }).click();
    await panel.getByText("Only words now").waitFor();
    await panel.getByRole("button", { name: "More about the lyrics" }).click();
    await page.getByRole("menuitem", { name: "Edit my words" }).click();
    await panel.getByRole("button", { name: "Delete yours" }).click();
    await panel.getByText("No lyrics found for this song.").waitFor();
  }));

void test("search finds a song, an album and an artist", () =>
  flow("search", DESK, async (page) => {
    await page.goto("/search");
    await page.locator("input[data-search]").fill("second wind");
    await page.getByText("Second Wind").first().waitFor();
    await page.locator("input[data-search]").fill("midnight");
    await row(page, "Midnight").waitFor();
    await page.locator("input[data-search]").fill("ana sample");
    await page.getByRole("link", { name: "Ana Sample" }).first().waitFor();
  }));

void test("an album's artist is put right", () =>
  flow("edit", DESK, async (page) => {
    const id = await openAlbum(page, "Lo fi");
    const { edition } = await ask<{ edition: { group: string } }>(page, `/api/library/releases/${id}`);
    await page.goto(`/edit/release_group/${edition.group}`);
    await page.getByLabel("By", { exact: true }).fill("Ana Sample; Bo Example");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    for (let i = 0; i < 40; i++) {
      const { items } = await ask<{ items: (Album & { artist: string })[] }>(page, "/api/library/albums?limit=50");
      if (items.find((a) => a.id === id)?.artist === "Ana Sample & Bo Example") return;
      await page.waitForTimeout(250);
    }
    assert.fail("the album keeps its old artist");
  }));

void test("a page opens with what it showed last time, while the server is slow", () =>
  flow("again", PHONE, async (page) => {
    await openAlbum(page, "First Light");
    await page.getByText("4 songs").first().waitFor();
    let slow = 0;
    await page.route(/\/api\/(library|discover|batch)/, async (route) => {
      slow++;
      await new Promise((resolve) => setTimeout(resolve, 5000));
      await route.continue().catch(() => undefined); // the page may be gone
    });
    await page.reload();
    await row(page, "Evening").waitFor({ timeout: 3000 });
    assert.ok(slow > 0, "the server was asked all the same");
  }));

void test("a heart pressed while the marks are still being read stays", () =>
  flow("heart", DESK, async (page) => {
    await openAlbum(page, "First Light");
    let late = 0;
    // Answered from before the press, and heard after it.
    await page.route(/\/api\/(likes\?|batch)/, async (route) => {
      const answer = await route.fetch();
      if ((await answer.text()).includes("feeling") || route.request().url().includes("likes?")) late++;
      await new Promise((resolve) => setTimeout(resolve, 1500));
      await route.fulfill({ response: answer }).catch(() => undefined); // the page may be gone
    });
    await page.reload();
    await row(page, "Evening").waitFor();
    const heart = row(page, "Evening").locator("button[aria-pressed]").first();
    await heart.click();
    await page.waitForTimeout(2500);
    assert.ok(late > 0, "the marks were read late");
    assert.equal(await heart.getAttribute("aria-pressed"), "true");
    await heart.click();
  }));

/** The app's bridge (lib/app.ts) with no connection: every request gets the app's own 503. */
function unreachable(): void {
  const body = new TextEncoder().encode('{"error":"The server can\'t be reached."}');
  const type = new TextEncoder().encode("application/json");
  const answer = new Uint8Array([503 >> 8, 503 & 255, type.length, ...type, ...body]).buffer;
  let calls = 0;
  Object.assign(window, {
    __TAURI_INTERNALS__: {
      transformCallback: () => ++calls,
      unregisterCallback: () => undefined,
      convertFileSrc: (path: string) => path,
      invoke: (command: string) => Promise.resolve(command === "api" ? answer : command === "account" ? { user: "tester", server: "http://chorus" } : null),
    },
  });
}

void test("the app opens without a connection, as who was signed in", async () => {
  const context = await browser.newContext({ ...PHONE, baseURL: URL, storageState: told(URL) });
  const page = await context.newPage();
  try {
    await page.addInitScript(unreachable);
    await page.addInitScript(() => { localStorage.setItem("chorus.me", JSON.stringify({ user: "tester", via: "device", admin: true })); });
    await page.goto("/");
    await page.getByRole("heading", { name: /(morning|afternoon|evening|night)$/ }).waitFor({ timeout: 8000 });
    await page.waitForTimeout(1000);
    assert.equal(await page.getByText("answered 503").count(), 0);
  } finally {
    await mkdir(SHOTS, { recursive: true });
    await page.screenshot({ path: `${SHOTS}/no-connection.png` });
    await context.close();
  }
});

/** The desktop app with a CD in its drive; the server knows the disc, and answers nothing else. */
function withDisc(): void {
  const disc = { first: 1, tracks: [{ start: 0, audio: true }, { start: 9000, audio: true }], end: 20_000 };
  const song = (number: number, title: string): object => ({ number, track: { id: `00000000-0000-7000-8000-00000000000${number}`, title, artist: "Burial", album: "Untrue", album_artist: "Burial", duration_ms: 120_000 } });
  const looked = { disc_id: "x", tell_url: null, copied: false, songs: [song(1, "Untitled"), song(2, "Archangel")] };
  const answer = (status: number, body: object): ArrayBuffer => {
    const type = new TextEncoder().encode("application/json");
    return new Uint8Array([status >> 8, status & 255, type.length, ...type, ...new TextEncoder().encode(JSON.stringify(body))]).buffer;
  };
  const asked: string[] = [];
  const told: ((message: object) => void)[] = [];
  Object.assign(window, {
    __TAURI_INTERNALS__: {
      transformCallback: (tell: (message: object) => void) => told.push(tell) - 1,
      unregisterCallback: () => undefined,
      convertFileSrc: (path: string) => path,
      invoke: (command: string, args: { channel?: { id: number } }, options?: { headers: Record<string, string> }) => {
        if (command !== "api") asked.push(command);
        document.documentElement.dataset["asked"] = asked.join(" ");
        if (command === "disc_views") told[args.channel?.id ?? 0]?.({ index: 0, message: disc });
        if (command === "disc_copy") { looked.copied = true; return Promise.resolve({ songs: 2, verified: 1 }); }
        const found = options?.headers["x-path"] === "/api/discs/look";
        return Promise.resolve(command === "api" ? answer(found ? 200 : 503, found ? looked : { error: "away" }) : command === "account" ? { user: "tester", server: "http://chorus" } : null);
      },
    },
  });
}

void test("the CD in the computer's drive is on Home", async () => {
  const context = await browser.newContext({ ...DESK, baseURL: URL, storageState: told(URL) });
  const page = await context.newPage();
  try {
    await page.addInitScript(withDisc);
    await page.addInitScript(() => { localStorage.setItem("chorus.me", JSON.stringify({ user: "tester", via: "device", admin: true, curate: true })); });
    await page.goto("/");
    const disc = page.getByRole("region", { name: "The CD in the drive" });
    await disc.getByText("Burial · CD · 2 songs").waitFor({ timeout: 8000 });
    await disc.getByRole("button", { name: "Songs" }).click();
    await disc.getByText("Archangel").click();
    // The songs are handed to the player's core when the disc is known and again before it plays.
    await page.waitForFunction(() => document.documentElement.dataset["asked"]?.includes("disc_songs disc_songs player") === true);
    await disc.getByRole("button", { name: "Copy", exact: true }).click();
    await page.getByText("Copied 2 songs, 1 checked").waitFor();
  } finally {
    await mkdir(SHOTS, { recursive: true });
    await page.screenshot({ path: `${SHOTS}/cd.png` });
    await context.close();
  }
});

void test("a corrected song is written into its file, and taken back", () =>
  flow("tags", DESK, async (page) => {
    const { items } = await ask<{ items: { id: string; recording: string; title: string }[] }>(page, "/api/library/tracks?limit=50");
    const tape = items.find((t) => t.title === "Tape");
    assert.ok(tape !== undefined);
    const album = async (title: string): Promise<void> => {
      for (let i = 0; i < 60; i++) {
        if ((await ask<Track>(page, `/api/library/tracks/${tape.id}`)).title === title) return;
        await page.waitForTimeout(250);
      }
      assert.fail(`the album never said ${title}`);
    };
    await page.goto(`/edit/recording/${tape.recording}`);
    await page.getByRole("textbox", { name: "Title", exact: true }).fill("Reel");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await page.getByText("Saved").first().waitFor();

    await page.getByRole("button", { name: "See what would change" }).click();
    await page.getByText("1 file would change.").waitFor();
    await page.getByText("Title: Tape → Reel").waitFor();
    await page.getByRole("button", { name: "Write into 1 file" }).click();
    await page.getByText("Written into 1 file.").waitFor();
    // The scan after it reads the file: the same song, by its new name.
    await album("Reel");
    await page.getByRole("button", { name: "Take it back" }).click();
    await page.getByText("Taken back in 1 file.").waitFor();
    await album("Tape");
    await page.goto("/tidy/changes");
    await page.getByText("Tags of 1 file").waitFor();
    await page.getByText(", taken back").first().waitFor();
  }));

void test("an artist turned away is on the page of what was learned, and comes back from there", () =>
  flow("learned", DESK, async (page) => {
    const { items } = await ask<{ items: { id: string; name: string }[] }>(page, "/api/library/artists?limit=50");
    const who = items.find((a) => a.name === "The Testers");
    assert.ok(who !== undefined);
    await page.goto(`/artist/${who.id}`);
    await page.getByRole("button", { name: "More about The Testers" }).click();
    await page.getByRole("menuitem", { name: "Never play The Testers again" }).click();
    await page.getByText("The Testers won’t play again unless you pick them.").waitFor();
    await page.getByRole("link", { name: "History" }).first().click();
    await page.getByRole("link", { name: "What it learned" }).click();
    await page.getByRole("heading", { name: "Never played again" }).waitFor();
    await page.getByRole("button", { name: "Play again" }).click();
    await page.getByRole("heading", { name: "Never played again" }).waitFor({ state: "detached" });
    await page.reload();
    await page.getByRole("link", { name: "What it learned" }).waitFor();
    await page.waitForLoadState("networkidle");
    assert.equal(await page.getByRole("button", { name: "Play again" }).count(), 0);
    // Somebody is found by name, what is set can be taken back, and all of it forgotten.
    const set = (say: number) => page.evaluate(async ([id, to]) => { await fetch(`/api/taste/artists/${id}`, { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ say: to }) }); }, [who.id, say] as const);
    await set(1);
    await page.reload();
    const find = page.getByRole("searchbox", { name: "Find in what it learned" });
    await find.fill("nobody like this");
    await page.getByText("Nothing learned about “nobody like this” yet.").waitFor();
    await find.fill("tésters");
    await page.locator(".hit", { hasText: "The Testers" }).click();
    if (process.env["CHORUS_E2E_PICTURES"] !== undefined) await page.screenshot({ path: `${SHOTS}/learned-find.png` });
    const much = page.getByRole("group", { name: "How much of The Testers" });
    await much.getByRole("button", { name: "Less" }).click();
    await page.getByText("Less of The Testers from now on.").waitFor();
    await page.getByRole("button", { name: "Undo" }).click();
    await much.getByRole("button", { name: "More", pressed: true }).waitFor();
    await page.getByRole("button", { name: "Start again with everything…" }).click();
    await page.getByRole("button", { name: "Start again", exact: true }).click();
    await page.getByText("Nothing yet. Listen for a while and it shows up here.").waitFor();
  }));

void test("a song's own menu turns its artist away, says so there, and takes it back", () =>
  flow("never again", DESK, async (page) => {
    await openAlbum(page, "Lo fi");
    const choose = async (name: string): Promise<void> => {
      await page.locator(".song-row").getByRole("button", { name: "More about Tape" }).click();
      await page.getByRole("menuitem", { name }).click();
    };
    await choose("Never play Ana Sample again");
    await page.getByText("Ana Sample won’t play again unless you pick them.").waitFor();
    await page.getByRole("button", { name: "Undo" }).click();
    await choose("Never play Ana Sample again");
    await choose("Play Ana Sample again");
    await page.getByText("Ana Sample can play again.").waitFor();
    await choose("Never play this song again");
    await page.getByText("Tape won’t play again unless you pick it.").waitFor();
    await choose("Play this song again");
  }));

/** The words and the filled part of the mark beside the song that plays. */
async function markSays(page: Page, says: RegExp, filled?: number): Promise<void> {
  const mark = page.getByRole("region", { name: "Player" }).getByRole("button", { name: says });
  await mark.waitFor();
  if (filled === undefined) return;
  assert.match(await mark.locator(".far").getAttribute("stroke-dasharray") ?? "", new RegExp(`^${String(filled)} `));
}

// The owner, 2026-12-26: the ring only turned, and stayed after the file had come.
void test("the mark of a download says each step, fills, and turns when the file is there", () =>
  flow("download mark", DESK, async (page) => {
    const { items } = await ask<{ items: Known[] }>(page, "/api/library/tracks?limit=50");
    const found = items.find((t) => t["title"] === "Drift");
    assert.ok(found !== undefined);
    const song: Known = found;
    let streamed = true;
    let rows: Row[] = [];
    await listed(page, () => rows);
    await page.route(new RegExp(`/api/library/tracks/${String(song["id"])}$`), async (route) => {
      await route.fulfill({ json: { ...song, streamed: streamed ? "ytmusic" : null } });
    });
    let events: WebSocketRoute | undefined;
    await page.routeWebSocket(/\/api\/events/, (ws) => { ws.connectToServer(); events = ws; });
    await openAlbum(page, "Slow");
    await row(page, "Drift").dblclick({ position: { x: 600, y: 8 } });
    await queueIs(page, ["> Drift", "Shore"]);
    // Away from its album, whose list says it is a file.
    await page.goto("/settings");
    await page.getByRole("button", { name: "Download Drift to the server" }).waitFor();

    const tell = (state: Row["state"] | undefined, now: object | null = null, more: Record<string, unknown> = {}): void => {
      if (state !== undefined) rows = [asked(song, state, more)];
      const at = now === null ? null : { recording: song.recording, bytes: 0, total: null, started_at: Date.now(), elapsed_ms: 1, ...now };
      events?.send(JSON.stringify({ type: "downloads", now: at, changed: state !== undefined }));
    };
    tell("waiting");
    await markSays(page, /Waiting its turn/, 8);
    tell(undefined, { step: "resolving" });
    await markSays(page, /Asking YouTube Music…/);
    tell(undefined, { step: "fetching", bytes: 400, total: 1000 });
    await markSays(page, /Downloading, 40%/, 40);
    tell("filed");
    await markSays(page, /Adding to the library/, 100);
    const trouble = { says: "The service refused.", help: "Try again later." };
    tell("failed", null, { reason: "refused", trouble });
    await markSays(page, /Couldn’t be downloaded\. The service refused\./);
    assert.equal(await page.getByRole("region", { name: "Player" }).locator(".far").count(), 0, "a failed one isn't on its way");
    streamed = false;
    tell("done", null, { finished_at: Date.now() });
    await page.getByRole("img", { name: "On the server", exact: true }).first().waitFor({ timeout: 3000 });
    assert.equal(await page.getByText("YouTube Music").count(), 0, "nor does anything say it streams");
  }));

void test("one's own data is downloaded in one file", () =>
  flow("own data", DESK, async (page) => {
    await page.goto("/settings/history");
    const button = page.locator("fieldset", { hasText: "Download your data" }).getByRole("button", { name: "Download" });
    const [saved] = await Promise.all([page.waitForEvent("download"), button.click()]);
    assert.equal(saved.suggestedFilename(), "chorus-data.zip");
    assert.equal(await saved.failure(), null);
  }));

void test("past listens are sent to a connected ListenBrainz only on purpose, and it says how many", () =>
  flow("send all listens", DESK, async (page) => {
    let waiting: { state: string; count: number }[] = [];
    const account = { id: "01a2b261-1786-74d2-9b4f-f6fd8608d5c2", protocol: "listenbrainz", base_url: "https://api.listenbrainz.org", user: "owner", account_name: "somebody", enabled: true, state: "active", last_error: null, last_ok_at: null, listens: waiting, jobs: [] };
    const lastfm = { ...account, id: "01a2b261-1786-74d2-9b4f-f6fd8608d5c3", protocol: "lastfm", base_url: "https://ws.audioscrobbler.com/2.0", account_name: "other" };
    let asked = 0;
    let left = { listens: 1240, from_there: 0 };
    await page.route(/\/api\/batch$/, (route) => route.fulfill({ status: 405 }));
    await page.route(/\/api\/sinks$/, (route) => route.fulfill({ json: { accounts: [{ ...account, listens: waiting }, lastfm], lastfm_available: true } }));
    await page.route(/\/api\/sinks\/[^/]+\/past(\?.*)?$/, (route) => {
      if (route.request().method() === "GET") return route.fulfill({ json: left });
      asked += 1;
      assert.match(route.request().url(), /from_there=false/);
      waiting = [{ state: "pending", count: 1240 }];
      left = { listens: 0, from_there: 0 };
      return route.fulfill({ json: { queued: 1240, minutes: 1 } });
    });
    await page.goto("/settings/history");
    // Last.fm takes nothing older than two weeks: only one of the two accounts offers it.
    const send = page.getByRole("menuitem", { name: "Send past listens…" });
    await page.getByRole("button", { name: "More about other" }).click();
    await page.getByRole("menuitem", { name: "Disconnect…" }).waitFor();
    assert.equal(await send.count(), 0);
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "More about somebody" }).click();
    await send.click();
    await page.getByText("Send 1,240 listens to ListenBrainz?").waitFor();
    assert.equal(asked, 0, "it asks first");
    await page.getByRole("button", { name: "Send them" }).click();
    await page.getByText("1,240 listens on the way. It takes about 1 minute.").waitFor();
    await page.getByText("1,240 listens waiting").waitFor();
    assert.equal(asked, 1);
    // With nothing left to send it isn't offered.
    await page.getByRole("button", { name: "More about somebody" }).click();
    await page.getByRole("menuitem", { name: "Disconnect…" }).waitFor();
    assert.equal(await send.count(), 0);
  }));

void test("what was bought at Bandcamp is marked in the library, and the account is in the settings", () =>
  flow("bandcamp", DESK, async (page) => {
    const { items } = await ask<{ items: { id: string; name: string }[] }>(page, "/api/library/albums");
    const album = items.find((a) => a.name === "Wire");
    assert.ok(album);
    let mine: object | null = null;
    // Each question by itself: inside a batch, the server's own answer would come instead of this one.
    await page.route(/\/api\/batch$/, (route) => route.fulfill({ status: 405 }));
    await page.route(/\/api\/bandcamp$/, (route) => (mine === null ? route.fulfill({ status: 404, json: { error: "none" } }) : route.fulfill({ json: mine })));
    await page.goto("/settings/history");
    await page.getByText("Connect Bandcamp").click();
    await page.getByLabel("Bandcamp cookie").waitFor();
    const bought = { id: "p1", artist: "Copper Kin", title: "Wire", album: album.id, state: "there", reason: null, next_try_at: null };
    mine = { name: "somebody", automatic: false, looked_at: Date.now(), next_look_at: Date.now() + 1e7, failure: null, to_come: 0, purchases: [bought] };
    await page.reload();
    await page.getByText("1 purchase in your library").waitFor();
    await page.goto("/albums");
    const card = page.getByRole("main").locator("article, li, div.card", { hasText: "Wire" }).filter({ hasText: "Copper Kin" }).last();
    await card.getByText("Bandcamp", { exact: true }).waitFor();
    assert.equal(await card.getByText("Bandcamp", { exact: true }).count(), 1);
    const wish = { url: "https://other.bandcamp.com/album/later", at: "bandcamp:https://other.bandcamp.com/album/later", artist: "Another", title: "Later", cover_url: null, ours: null };
    const news = [{ ...wish, title: "Newest", url: "https://other.bandcamp.com/album/newest", at: "bandcamp:https://other.bandcamp.com/album/newest" }];
    await page.route(/\/api\/bandcamp\/lists$/, (route) => route.fulfill({ json: { wishes: [{ ...wish, title: "Wire", artist: "Copper Kin", ours: album.id }, wish], news } }));
    const filter = page.getByRole("button", { name: "Bandcamp", exact: true });
    await filter.click();
    await page.getByRole("link", { name: "Later" }).waitFor();
    await page.getByRole("link", { name: "Newest" }).waitFor();
    assert.equal(await page.getByRole("link", { name: "Wire" }).count(), 1, "what was bought isn't wished for as well");
    await filter.click();
    await page.getByRole("link", { name: "Later" }).waitFor({ state: "detached" });
  }));

void test("a problem somebody writes down is on the Server page, with what happened before it", () =>
  flow("report", DESK, async (page) => {
    await openAlbum(page, "First Light");
    await page.getByRole("button", { name: "tester", exact: true }).click();
    await page.getByRole("menuitem", { name: "Report a problem" }).click();
    await page.getByRole("textbox", { name: "What went wrong" }).fill("The bar went away");
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByText("Thank you.").waitFor();
    await page.goto("/server/activity");
    const row = page.getByRole("listitem").filter({ hasText: "The bar went away" });
    await row.getByText("tester wrote").waitFor();
    await row.getByText("What happened before").click();
    await row.getByText("At /album/").waitFor();
    await row.getByRole("button", { name: "Dealt with" }).click();
    await row.waitFor({ state: "detached" });
  }));

void test("a fault of the server offers to report it, once; a refusal doesn't", () =>
  flow("report offered", DESK, async (page) => {
    await openAlbum(page, "First Light");
    let status = 409;
    await page.route(/\/api\/likes\//, (route) => (route.request().method() === "PUT" ? route.fulfill({ status, json: { error: `It says ${String(status)}` } }) : route.continue()));
    const heart = row(page, "Morning").getByRole("button", { name: /^Love/ });
    const offer = page.getByRole("status").getByRole("button", { name: "Report it" });
    const love = async (): Promise<void> => {
      await row(page, "Morning").hover();
      await heart.click();
      await page.getByRole("status").getByText(`It says ${String(status)}`).waitFor();
    };
    await love();
    assert.equal(await offer.count(), 0, "a refusal is no fault");
    status = 500;
    await love();
    if (process.env["CHORUS_E2E_PICTURES"] !== undefined) await page.screenshot({ path: `${SHOTS}/report-offer.png` });
    await offer.click();
    assert.match(await page.getByRole("textbox", { name: "What went wrong" }).inputValue(), /It says 500/);
    await page.getByRole("button", { name: "Send" }).click();
    await page.getByText("Thank you.").waitFor();
    await love();
    assert.equal(await offer.count(), 0, "not again about the same");

    // Without batches each read is asked for by itself; the genres were never opened, so no older answer stands in.
    await page.route("**/api/batch", (route) => route.fulfill({ status: 404 }));
    await page.route(/\/api\/genres$/, (route) => route.fulfill({ status: 500, json: { error: "No genres" } }));
    await page.goto("/genres");
    await page.getByRole("main").getByRole("button", { name: "Report it" }).waitFor();
    if (process.env["CHORUS_E2E_PICTURES"] !== undefined) await page.screenshot({ path: `${SHOTS}/report-page.png` });
    await page.getByRole("navigation", { name: "Places" }).getByRole("button", { name: "Report a problem" }).click();
    await page.getByRole("textbox", { name: "What went wrong" }).waitFor();
  }));

void test("a heart given on another device shows on the open list of loved songs, and goes again", () =>
  flow("loved elsewhere", DESK, async (page) => {
    const { items } = await ask<{ items: { title: string; recording: string }[] }>(page, "/api/library/tracks?limit=50");
    const song = items.find((t) => t.title === "Spool");
    assert.ok(song !== undefined, "Spool was scanned");
    await page.goto("/loved");
    await page.getByText("Love a song with its heart and it shows up here.").or(page.locator(".song-row").first()).waitFor();
    const row = page.locator(".song-row", { hasText: "Spool" });
    assert.equal(await row.count(), 0);
    const heart = `/api/likes/${song.recording}`;
    const headers = { origin: URL };
    assert.ok((await page.context().request.put(heart, { headers, data: { feeling: "love" } })).ok());
    await row.waitFor();
    assert.ok((await page.context().request.delete(heart, { headers })).ok());
    await row.waitFor({ state: "detached" });
  }));

void test("an open playlist follows an album's new name", () =>
  flow("renamed elsewhere", DESK, async (page) => {
    const { items } = await ask<{ items: { title: string; recording: string }[] }>(page, "/api/library/tracks?limit=50");
    const song = items.find((t) => t.title === "Spool");
    const wire = (await albums(page)).get("Wire");
    assert.ok(song !== undefined && wire !== undefined, "Spool and Wire were scanned");
    const { request } = page.context();
    const headers = { origin: URL };
    const made = await request.post("/api/playlists", { headers, data: { name: "Names" } });
    // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the server's own shape
    const { id }: { id: string } = await made.json();
    assert.ok((await request.post(`/api/playlists/${id}/entries`, { headers, data: { recordings: [song.recording] } })).ok());
    await page.goto(`/playlist/${id}`);
    const row = (album: string): Promise<void> => page.locator(".song-row", { hasText: "Spool" }).filter({ hasText: album }).waitFor();
    await row("Wire");
    const rename = async (title: string): Promise<void> => {
      assert.ok((await request.patch(`/api/library/releases/${wire}`, { headers, data: { title } })).ok());
    };
    await rename("Cable");
    try {
      assert.ok(JSON.stringify(await ask(page, `/api/playlists/${id}`)).includes('"Cable"'), "the server says it");
      await row("Cable");
    } finally {
      await rename("Wire");
      await request.delete(`/api/playlists/${id}`, { headers });
    }
  }));

void test("every page opens, on a desktop and on a phone", async () => {
  const pages = [
    "/", "/search", "/search?q=calm", "/albums", "/artists", "/songs", "/loved", "/history", "/playlists", "/now", "/now/more", "/marks", "/links", "/stats", "/learned", "/history/%22Calm%22", "/genres", "/composers", "/label/Quay%20%26%20Sons",
    "/downloads", "/device", "/settings", "/settings/playing", "/settings/history", "/settings/apps", "/settings/account", "/tidy", "/tidy/changes", "/tidy/names", "/tidy/sources",
    "/server", "/server/people", "/server/sources", "/server/settings", "/server/activity",
  ];
  for (const on of [DESK, PHONE]) {
    await flow(on === DESK ? "pages-desk" : "pages-phone", on, async (page) => {
      const { items } = await ask<{ items: { id: string }[] }>(page, "/api/library/artists?limit=1");
      for (const path of [...pages, `/artist/${items[0]?.id ?? ""}`]) {
        await page.goto(path);
        await page.waitForTimeout(400);
        const text = await page.locator("body").innerText();
        assert.ok(text.trim().length > 0, `${path} is empty`);
        assert.equal(await page.locator(".failed").count(), 0, `${path} could not be loaded: ${text.slice(0, 300)}`);
        assert.doesNotMatch(text, /Something went wrong|Nothing is here at this address|No connection to the server/, path);
      }
    });
  }
});

void test("a deleted account is off at once and can be brought back", async () => {
  await flow("delete an account", DESK, async (page) => {
    await page.goto("/server/people");
    await page.getByLabel("Name of a new person").fill("leaver");
    await page.getByText("Somebody who shares your library").click();
    await page.getByRole("button", { name: "Add leaver" }).click();
    await page.getByRole("button", { name: "More about leaver" }).click();
    await page.getByText("Delete the account…").click();
    await page.getByText("Until then you can bring them back.").waitFor();
    await page.getByRole("button", { name: "Delete the account", exact: true }).click();
    await page.getByText("everything of theirs is erased on").waitFor();
    await page.getByRole("button", { name: "Bring back" }).click();
    await page.getByRole("button", { name: "More about leaver" }).waitFor();
  });
});

void test("a guest has every place, and an empty library", async () => {
  await flow("make a guest", DESK, async (page) => {
    await page.goto("/server/people");
    await page.getByRole("button", { name: "More about friend" }).click();
    await page.getByText("Make them a guest…").click();
    await page.getByRole("button", { name: "Make them a guest", exact: true }).click();
    await page.getByText("guest, saves no files here").waitFor();
    // Added as one.
    await page.getByLabel("Name of a new person").fill("visitor");
    const add = page.getByRole("button", { name: "Add visitor" });
    await page.getByText("A guest, for a friend").click();
    await add.click();
    await page.getByText("visitor is added.").waitFor();
    assert.equal(await page.getByText("guest, saves no files here").count(), 2);
  });
  // The same places as anybody's. What brings files to the server is not there.
  const bars = [
    { on: DESK, has: ["Home", "Search", "History", "Albums", "Artists", "Songs", "Loved songs", "Genres", "Wanted", "Playlists"], not: ["Server", "Downloads"] },
    { on: PHONE, has: ["Home", "Search", "Library", "History"], not: ["Server", "Downloads"] },
  ];
  for (const { on, has, not } of bars) {
    await flow("a guest", on, async (page) => {
      const refused: string[] = [];
      page.on("response", (r) => { if (r.status() === 403) refused.push(`${r.request().method()} ${r.url()}`); });
      const places = page.getByRole("navigation", { name: "Places" });
      if (on === DESK) await places.getByText("More", { exact: true }).click();
      for (const name of has) await places.getByRole("link", { name }).first().waitFor();
      for (const name of not) assert.equal(await places.getByRole("link", { name, exact: true }).count(), 0, name);
      await page.goto("/");
      await page.getByText("No albums here yet").waitFor();
      for (const to of ["/", "/albums", "/songs", "/artists", "/genres", "/wanted", "/stats", "/search", "/playlists", "/loved", "/history", "/settings/history"]) {
        await page.goto(to);
        await page.getByRole("heading", { level: 1 }).first().waitFor();
        await page.waitForLoadState("networkidle").catch(() => undefined);
      }
      // Nor is anything offered that only files on the server have (owner, 2026-12-26).
      await page.goto("/songs");
      await page.getByRole("heading", { level: 1 }).first().waitFor();
      assert.equal(await page.getByText("On the server", { exact: true }).count(), 0, "a part that is always empty");
      await page.goto("/settings/playing");
      await page.getByText("Go on as a radio").first().waitFor();
      assert.equal(await page.getByText("When a song has several files").count(), 0);
      assert.deepEqual(refused, []);
    }, "friend");
  }
});

void test("an album a guest loves is on their first page, and nothing calls their library empty", async () => {
  let album: { id: string; name: string } | undefined;
  await flow("an album for a guest", DESK, async (page) => {
    // The one that streams too: of the owner's files a guest is never told, nor of a stream before it is shared.
    const { items } = await ask<{ items: { id: string; name: string }[] }>(page, "/api/library/albums");
    album = items.find((a) => a.name === "Fence");
    const songs = await ask<{ items: { recording: string; title: string }[] }>(page, "/api/library/tracks");
    const gate = songs.items.find((t) => t.title === "Gate");
    assert.ok(gate);
    const send = async (method: "post" | "put", path: string, data: object): Promise<string> => {
      const answer = await page.context().request[method](path, { data, headers: { Origin: URL } });
      assert.ok(answer.ok(), `${path}: ${String(answer.status())}`);
      return answer.text();
    };
    const list = /"id":"([^"]+)"/.exec(await send("post", "/api/playlists", { name: "A gate for a guest" }))?.[1] ?? "";
    await send("post", `/api/playlists/${list}/entries`, { recordings: [gate.recording] });
    await send("put", `/api/playlists/${list}/members`, { user: "friend", role: "viewer" });
  });
  assert.ok(album);
  const { id, name } = album;
  await flow("a guest loves an album", DESK, async (page) => {
    const star = `/api/stars/release/${id}`;
    const loved = await page.context().request.put(star, { headers: { Origin: URL } });
    assert.ok(loved.ok(), String(loved.status()));
    await page.goto("/");
    await page.locator("section", { hasText: "Newly added" }).getByText(name).first().waitFor();
    assert.equal(await page.getByText("No albums here yet").count(), 0);
    await page.context().request.delete(star, { headers: { Origin: URL } });
  }, "friend");
});

void test("a guest brings a playlist and what they heard out of Spotify's file", () =>
  flow("a guest imports", PHONE, async (page) => {
    const song = (trackName: string, artistName: string): object => ({ track: { trackName, artistName, albumName: "Fence", trackUri: null }, addedDate: "2021-03-04" });
    const lists = { playlists: [
      { name: "Out of Spotify", items: [song("Gate", "Birch Row"), song("Nowhere to be found", "Nobody")] },
      { name: "Left behind", items: [song("Gate", "Birch Row")] },
    ] };
    const heard = [{ endTime: "2024-01-31 18:05", artistName: "Birch Row", trackName: "Gate", msPlayed: 48_000 }];
    const file = (name: string, holds: object): { name: string; mimeType: string; buffer: Buffer } => ({ name, mimeType: "application/json", buffer: Buffer.from(JSON.stringify(holds)) });
    await page.goto("/playlists");
    await page.getByRole("button", { name: "New playlist or folder" }).click();
    await page.getByRole("menuitem", { name: /^Import playlists/ }).click();
    const box = page.getByRole("dialog", { name: "Import playlists" });
    await box.locator("input[type=file]").setInputFiles([file("Playlist1.json", lists), file("StreamingHistory_music_0.json", heard)]);
    await box.getByText("Your listening history in it too").waitFor();
    await box.getByLabel(/^Left behind/).uncheck();
    await page.screenshot({ path: `${SHOTS}/import-playlists.png` });
    await box.getByRole("button", { name: "Import 1 playlist (2 songs)" }).click();
    await page.getByRole("heading", { level: 1, name: "Out of Spotify" }).waitFor();
    await page.goto("/playlists");
    await page.getByRole("main").getByText("Out of Spotify").first().waitFor();
    assert.equal(await page.getByText("Left behind").count(), 0);
    const listens = async (): Promise<number> => (await ask<{ reports: { stored: number }[]; state: string }[]>(page, "/api/imports")).filter((i) => i.state === "done").flatMap((i) => i.reports).reduce((n, r) => n + r.stored, 0);
    for (let i = 0; i < 40 && await listens() === 0; i++) await page.waitForTimeout(250);
    assert.equal(await listens(), 1);
  }, "friend"));

void test("a guest's day: a shared playlist, their own, what they hear", async () => {
  // Shared by the owner: songs of files, which play for the guest as streams, and nothing says that somebody has them.
  await flow("share with a guest", DESK, async (page) => {
    const post = async (method: "post" | "put", path: string, data: object): Promise<{ id: string }> => {
      const answer = await page.context().request[method](path, { data });
      assert.ok(answer.ok(), `${path}: ${String(answer.status())}`);
      // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- what is read of it is checked by its use
      const body: { id: string } = await answer.json();
      return body;
    };
    const songs = await ask<{ items: { recording: string }[] }>(page, "/api/library/tracks");
    const list = await post("post", "/api/playlists", { name: "For a guest" });
    await post("post", `/api/playlists/${list.id}/entries`, { recordings: songs.items.slice(0, 2).map((s) => s.recording) });
    await post("put", `/api/playlists/${list.id}/members`, { user: "friend", role: "viewer" });
  });
  await flow("a guest's day", DESK, async (page) => {
    const refused: string[] = [];
    page.on("response", (r) => { if (r.status() === 403) refused.push(`${r.request().method()} ${r.url()}`); });
    await page.goto("/playlists");
    await page.getByRole("main").getByRole("link", { name: /For a guest/ }).first().click();
    await page.getByRole("heading", { level: 1, name: "For a guest" }).waitFor();
    assert.equal(await page.getByText(/Not looked for yet|No answer yet|file is gone/).count(), 0);
    await page.locator(".song-row").first().dblclick({ position: { x: 400, y: 8 } });
    await sounds(page);

    await page.goto("/playlists");
    await page.getByRole("main").getByRole("button", { name: "New playlist" }).click();
    await page.getByRole("menuitem", { name: "New playlist…" }).click();
    await page.getByLabel("Name", { exact: true }).fill("My own");
    await page.getByRole("button", { name: "Create" }).click();
    await page.getByRole("heading", { level: 1, name: "My own" }).waitFor();

    await page.goto("/settings/apps");
    await page.getByRole("button", { name: "Make a key" }).waitFor();
    assert.equal(await page.getByRole("button", { name: "Make a password" }).count(), 0);
    assert.deepEqual(refused, []);
  }, "friend");
});

// The test server asks nobody outside, so its answer is made here.
for (const [device, on] of [["desk", DESK], ["phone", PHONE]] as const) {
  void test(`what is to come is a shelf of its own on a ${device}`, () => flow(`coming ${device}`, on, async (page) => {
    const album = (title: string, artist: string, date: string): object => ({ at: `musicbrainz:release_group:${title}`, title, artist, date });
    const shelves = [
      { kind: "new_releases", albums: [album("Out Already", "The Testers", "2026-12-18")] },
      { kind: "coming_releases", albums: [album("Tomorrow's Tape", "Ana Sample", "2027-01-02"), album("A Very Long Name for a Record Still to Come", "Birch Row", "2027-03-19")] },
      { kind: "of_a_later_server", albums: [] },
    ];
    await page.route("**/api/discover/home", (route) => route.fulfill({ json: { shelves } }));
    await page.goto("/search");
    const shelf = page.locator("section", { hasText: "Coming soon" }).last();
    await shelf.getByText("Tomorrow's Tape").waitFor();
    assert.match(await shelf.innerText(), /Tomorrow's Tape\s+Ana Sample · 2 Jan[\s\S]*Birch Row · 19 Mar/);
    assert.doesNotMatch(await shelf.innerText(), /Out Already/);
    if (process.env["CHORUS_E2E_PICTURES"] !== undefined) await page.screenshot({ path: `${SHOTS}/coming-${device}.png` });
  }));
}

void test("a new browser is told once what chorus is, and who has no files nothing of them", async () => {
  for (const [who, says] of [["tester", "Your own files stand beside"], ["friend", "Songs from YouTube Music, SoundCloud"]] as const) {
    const context = await browser.newContext({ ...PHONE, baseURL: URL });
    const page = await context.newPage();
    page.setDefaultTimeout(10_000);
    try {
      await page.goto("/");
      await page.locator("input:not([type=password])").first().fill(who);
      await page.locator("input[type=password]").fill(`${who}-password`);
      await page.keyboard.press("Enter");
      const told = page.getByRole("dialog", { name: "Welcome to chorus" });
      await told.getByText(says).waitFor();
      await mkdir(SHOTS, { recursive: true });
      await page.screenshot({ path: `${SHOTS}/news-${who}.png` });
      await told.getByRole("button", { name: "Start listening" }).click();
      await told.waitFor({ state: "detached" });
      await page.reload();
      await page.getByRole("navigation", { name: "Places" }).waitFor();
      await page.waitForTimeout(500);
      assert.equal(await told.count(), 0);
    } finally {
      await context.close();
    }
  }
});
