// A guest beside a member who has a library of their own with nothing in it: both do the same, and are then shown the
// same on every page, but for what `ONLY` says (owner, 2026-12-26). After the other files: it adds two people.
import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import { after, before, test } from "node:test";
import { chromium, type Browser, type Page } from "playwright";
import { told } from "./told.ts";

const URL = process.env["CHORUS_E2E_URL"] ?? "http://127.0.0.1:4610";
const SHOTS = process.env["CHORUS_E2E_SHOTS"] ?? "e2e/shots";
const PLACES = ["/", "/search", "/albums", "/artists", "/songs", "/loved", "/genres", "/playlists", "/wanted", "/history", "/stats",
  "/settings", "/settings/playing", "/settings/history", "/settings/apps", "/settings/account"];

/** What only one of them is shown, and why. Anything else that differs is a fault. */
const ONLY: Record<"member" | "guest", readonly (readonly [RegExp, string])[]> = {
  member: [
    [/^(Downloads|Upload)$/, "files on the server"],
    [/^Download (to the server|a song to the server when I love it)$/, "files on the server"],
    [/^(All|On the server|Only yours)$/, "a guest's music all streams: there are no parts to choose between"],
    [/^(Save its files \(ZIP\)|Which files play…)$/, "files on the server"],
    [/^When a song has several files/, "a guest's songs have none"],
    [/^Albums you would like to have\. An album is ticked off by itself/, "it is once its files are here"],
    [/^The albums you bought there .* You can download them from their menu\.$/, "files on the server"],
    [/^(Make a password$|Other music apps )/, "OpenSubsonic apps play files"],
    [/^More…$/, "with the lines about files, an album's menu is long enough to fold"],
  ],
  guest: [
    [/^Albums you would like to have\. Take one off/, "nothing else can tell"],
    [/^The albums you bought there .* stream right away\.$/, "they do, and that is all"],
    [/^(Make a key$|An app that notes what you play elsewhere )/, "a scrobbler is the only app of others that works"],
    [/^Copy link$/, "it is behind More… for a member"],
  ],
};
const allowed = (who: "member" | "guest", said: string): boolean => ONLY[who].some(([what]) => what.test(said));

let browser: Browser;
before(async () => { browser = await chromium.launch(); });
after(async () => { await browser.close(); });

async function as(who: string, steps: (page: Page) => Promise<void>): Promise<void> {
  const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, baseURL: URL, storageState: told(URL), extraHTTPHeaders: { Origin: URL } });
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  try {
    await page.goto("/");
    await page.locator("input:not([type=password])").first().fill(who);
    await page.locator("input[type=password]").fill(`${who}-password`);
    await page.keyboard.press("Enter");
    await page.getByRole("navigation", { name: "Places" }).waitFor();
    await steps(page);
  } catch (e) {
    await mkdir(SHOTS, { recursive: true });
    await page.screenshot({ path: `${SHOTS}/standing-${who}.png` });
    throw e;
  } finally {
    await context.close();
  }
}

/** Send it as the page, and read the answer. */
async function send<T>(page: Page, method: "get" | "post" | "put", path: string, data?: object): Promise<T> {
  const answer = await page.context().request[method](path, data === undefined ? {} : { data });
  assert.ok(answer.ok(), `${method} ${path}: ${String(answer.status())}`);
  const text = await answer.text();
  // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- the caller names the shape
  const body: T = text === "" ? null : JSON.parse(text);
  return body;
}

/** Every heading, button, link and sentence on the screen, without the person's name. */
async function shown(page: Page, who: string): Promise<Set<string>> {
  const said = await page.locator("h1, h2, h3, button, a, summary, label, [role=menuitem], p").evaluateAll((all) =>
    all.filter((e) => e.checkVisibility()).map((e) => (e.getAttribute("aria-label") ?? e.textContent).replaceAll(/\s+/g, " ").trim()));
  return new Set(said.filter((s) => s !== "").map((s) => s.replaceAll(who, "(name)").replaceAll(/\d+/g, "#")));
}

async function everything(page: Page, who: string): Promise<Map<string, Set<string>>> {
  const all = new Map<string, Set<string>>();
  const settled = async (): Promise<void> => {
    await page.waitForLoadState("networkidle").catch(() => undefined);
    await page.waitForTimeout(300);
  };
  for (const to of PLACES) {
    await page.goto(to);
    await page.getByRole("heading", { level: 1 }).first().waitFor();
    await settled();
    all.set(to, await shown(page, who));
  }
  for (const [name, at] of [["album", "/albums"], ["playlist", "/playlists"]] as const) {
    await page.goto(at);
    await settled();
    await page.getByRole("main").getByRole("button", { name: /^More about/ }).first().click();
    await page.getByRole("menuitem").first().waitFor();
    all.set(`the menu of an ${name}`, await shown(page, who));
    await page.keyboard.press("Escape");
  }
  await page.goto("/loved");
  await page.locator(".song-row").first().click({ button: "right" });
  await page.getByRole("menuitem").first().waitFor();
  all.set("the menu of a song", await shown(page, who));
  return all;
}

void test("a guest is shown what a member with an empty library is", { timeout: 240_000 }, async () => {
  let [album, song] = ["", ""];
  await as("tester", async (page) => {
    for (const [name, guest] of [["mia", false], ["gus", true]] as const) {
      await send(page, "post", "/api/admin/users", { name, guest, password: `${name}-password` });
    }
    const albums = await send<{ items: { id: string; name: string }[] }>(page, "get", "/api/library/albums?limit=50");
    album = albums.items.find((a) => a.name === "Fence")?.id ?? "";
    const songs = await send<{ items: { recording: string; title: string }[] }>(page, "get", "/api/library/tracks?limit=50");
    song = songs.items.find((t) => t.title === "Gate")?.recording ?? "";
    assert.ok(album !== "" && song !== "", "the library is as run.sh made it");
    // Nobody is told of another library's songs before one is shared with them.
    const shared = await send<{ id: string }>(page, "post", "/api/playlists", { name: "Shared with both" });
    await send(page, "post", `/api/playlists/${shared.id}/entries`, { recordings: [song] });
    for (const user of ["mia", "gus"]) await send(page, "put", `/api/playlists/${shared.id}/members`, { user, role: "viewer" });
  });
  const seen = new Map<string, Map<string, Set<string>>>();
  for (const who of ["mia", "gus"]) {
    await as(who, async (page) => {
      await send(page, "put", `/api/stars/release/${album}`);
      await send(page, "put", `/api/likes/${song}`, { feeling: "love" });
      const list = await send<{ id: string }>(page, "post", "/api/playlists", { name: "The same" });
      await send(page, "post", `/api/playlists/${list.id}/entries`, { recordings: [song] });
      seen.set(who, await everything(page, who));
    });
  }
  const [member, guest] = [seen.get("mia"), seen.get("gus")];
  assert.ok(member && guest);
  const faults: string[] = [];
  for (const [at, theirs] of member) {
    const its = guest.get(at) ?? new Set<string>();
    for (const s of theirs) if (!its.has(s) && !allowed("member", s)) faults.push(`${at}: only the member is shown “${s}”`);
    for (const s of its) if (!theirs.has(s) && !allowed("guest", s)) faults.push(`${at}: only the guest is shown “${s}”`);
  }
  assert.deepEqual(faults, []);
  // The same is not enough: what both loved is there.
  for (const at of ["/", "/albums"]) assert.ok([...(guest.get(at) ?? [])].some((s) => s.includes("Fence")), `the loved album is on ${at}`);
});
