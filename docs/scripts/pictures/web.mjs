// web.mjs ready URL: waits until the library is read.   web.mjs OUT URL: the web app's pictures into OUT.
import { createRequire } from "node:module";
const { chromium } = createRequire(new URL("../../../web/package.json", import.meta.url))("playwright");
const [what, url] = process.argv.slice(2);
const browser = await chromium.launch({ args: ["--autoplay-policy=no-user-gesture-required", "--mute-audio"] });
const context = await browser.newContext({ baseURL: url, viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1.5, colorScheme: "dark" });
const page = await context.newPage();
page.setDefaultTimeout(20000);
await page.goto("/");
await page.locator("input:not([type=password])").first().fill("owner");
await page.locator("input[type=password]").fill("demo-password");
await page.keyboard.press("Enter");
await page.waitForTimeout(2500);
const get = async (path) => (await context.request.get(path)).json();
if (what === "ready") {
  let songs = -1;
  for (let i = 0; i < 40; i++) {
    const now = (await get("/api/library/tracks?limit=200")).items.length;
    if (now > 0 && now === songs) break;
    songs = now;
    await page.waitForTimeout(1500);
  }
  console.log(songs, "songs read");
} else {
  const albums = (await get("/api/library/albums?limit=50")).items;
  for (const name of ["Rainy Sundays", "Road Home", "Dinner, Slowly", "Focus", "Songs for the Ferry"]) await context.request.post("/api/playlists", { data: { name } });
  const album = (name) => `/album/${albums.find((a) => a.name === name).id}`;
  // Every page in a look of its own (web/src/lib/prefs.svelte.ts).
  const pages = [
    { name: "home", path: "/", theme: "lamplight" },
    { name: "album", path: album("Harbour Lights"), theme: "harbour" },
    { name: "player", path: "/now", theme: "iris", panel: "lyrics" },
    { name: "albums", path: "/albums", theme: "citrus", mode: "light" },
    { name: "wide", path: album("Copper Sun"), theme: "cherry", layout: "wide" },
    { name: "statistics", path: "/stats", theme: "pine", frame: "lines" },
    { name: "songs", path: "/songs", theme: "reef", mode: "light" },
  ];
  await page.goto(album("Harbour Lights"));
  await page.locator(".song-row").first().dblclick();
  await page.waitForTimeout(10000);
  for (const { name, path, ...look } of pages) {
    await page.evaluate((mine) => {
      const kept = JSON.parse(localStorage.getItem("chorus.prefs") ?? "{}");
      localStorage.setItem("chorus.prefs", JSON.stringify({ ...kept, mode: "dark", layout: "panes", frame: "sheet", panel: "next", ...mine }));
    }, look);
    await page.goto(path);
    await page.waitForTimeout(1500);
    await page.keyboard.press("Space"); // a page opened anew is paused
    await page.mouse.move(720, 899);
    await page.waitForTimeout(1500);
    await page.screenshot({ path: `${what}/${name}.png` });
  }
}
await browser.close();
