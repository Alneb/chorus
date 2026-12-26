// The browser's own player and the keys of an earphone, in Chromium and, where it is installed, Firefox.
// Started by run.sh, as flows.test.ts.
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { test } from "node:test";
import { chromium, firefox, type BrowserType, type LaunchOptions, type Page } from "playwright";
import { told } from "./told.ts";

const URL = process.env["CHORUS_E2E_URL"] ?? "http://127.0.0.1:4610";

interface Seen { title: string | undefined; state: string; sounding: boolean; at: number; place: MediaPositionState | undefined }

declare global {
  interface Window {
    pressed: (action: string, details: Omit<MediaSessionActionDetails, "action">) => void;
    seen: () => Seen;
  }
}

/** Press a key twice, as a loose earphone does. */
const press = (page: Page, action: string, details: Omit<MediaSessionActionDetails, "action"> = {}): Promise<void> =>
  page.evaluate(([a, d]) => {
    for (let i = 0; i < 2; i++) window.pressed(a, d);
  }, [action, details] as const);

const seen = (page: Page): Promise<Seen> => page.evaluate(() => window.seen());

/** Look until it is as told. */
async function until(page: Page, what: string, right: (s: Seen) => boolean): Promise<void> {
  let s = await seen(page);
  for (let i = 0; i < 40 && !right(s); i++) {
    await page.waitForTimeout(200);
    s = await seen(page);
  }
  assert.ok(right(s), `${what}: ${JSON.stringify(s)}`);
}

async function keys(kind: BrowserType, options: LaunchOptions): Promise<void> {
  const browser = await kind.launch(options);
  try {
    const page = await browser.newPage({ baseURL: URL, storageState: told(URL), viewport: { width: 1400, height: 900 } });
    await page.addInitScript(() => {
      const made: HTMLAudioElement[] = [];
      const Sound = window.Audio;
      window.Audio = new Proxy(Sound, { construct: () => { const a = new Sound(); made.push(a); return a; } });
      const session = navigator.mediaSession;
      const handlers = new Map<MediaSessionAction, MediaSessionActionHandler>();
      const set = session.setActionHandler.bind(session);
      session.setActionHandler = (action, handler) => {
        set(action, handler);
        if (handler !== null) handlers.set(action, handler);
      };
      let place: MediaPositionState | undefined;
      const put = session.setPositionState.bind(session);
      session.setPositionState = (state) => {
        put(state);
        place = state;
      };
      window.pressed = (name, details) => {
        for (const [action, handler] of handlers) if (action === name) handler({ ...details, action });
      };
      window.seen = () => {
        const on = made.find((a) => !a.paused);
        return { title: session.metadata?.title, state: session.playbackState, sounding: on !== undefined, at: on?.currentTime ?? 0, place };
      };
    });
    await page.goto("/");
    await page.locator("input:not([type=password])").first().fill("tester");
    await page.locator("input[type=password]").fill("tester-password");
    await page.keyboard.press("Enter");
    await page.getByRole("navigation", { name: "Places" }).waitFor();
    await page.goto("/albums");
    await page.getByRole("link", { name: "Slow" }).first().click();
    await page.locator(".song-row", { hasText: "Drift" }).first().dblclick({ position: { x: 600, y: 8 } });
    await until(page, "the song is told", (s) => s.title === "Drift" && s.state === "playing" && s.sounding && Math.round(s.place?.duration ?? 0) === 420);
    await press(page, "pause");
    await until(page, "pause pauses, twice too", (s) => s.state === "paused" && !s.sounding);
    await press(page, "play");
    await until(page, "play plays, twice too", (s) => s.state === "playing" && s.sounding);
    await press(page, "seekto", { seekTime: 200 });
    await until(page, "a place in the song", (s) => s.at >= 200 && s.at < 210 && (s.place?.position ?? 0) >= 200);
    await press(page, "stop");
    await until(page, "stop stops", (s) => s.state === "paused" && !s.sounding);
    await page.evaluate(() => {
      window.pressed("play", {});
      window.pressed("stop", {});
    });
    await page.waitForTimeout(1500);
    await until(page, "a stop right after a play counts", (s) => s.state === "paused" && !s.sounding);
    await press(page, "play");
    await press(page, "seekto", { seekTime: 418 });
    await until(page, "the next song is told too", (s) => s.title === "Shore" && s.state === "playing" && s.sounding && Math.round(s.place?.duration ?? 0) === 47);
  } finally {
    await browser.close();
  }
}

void test("an earphone's keys and the browser's own player, in Chromium", () =>
  keys(chromium, { args: ["--autoplay-policy=no-user-gesture-required"] }));

void test("and in Firefox", { skip: existsSync(firefox.executablePath()) ? false : "Firefox isn't installed" }, () =>
  keys(firefox, { firefoxUserPrefs: { "media.autoplay.default": 0 } }));
