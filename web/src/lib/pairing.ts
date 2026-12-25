// The words of the pairing page (/pair, docs/design/AUTH.md §"Device pairing"): the code as it
// is typed, and what the server says about the device, in plain words. Pure, so `npm test` checks it.
import type { Schemas } from "./api/client";

/** The letters a code is made of (chorus-auth `pairing::ALPHABET`): no vowels, no look-alikes. */
const LETTERS = "BCDFGHJKLMNPQRSTVWXZ";
const LENGTH = 8;

/** What was typed, shown the way the device shows it: upper case, `XXXX-XXXX`. Other characters drop. */
export function shapeCode(typed: string): string {
  const letters = typed.toUpperCase().replace(new RegExp(`[^${LETTERS}]`, "g"), "").slice(0, LENGTH);
  return letters.length > LENGTH / 2 ? `${letters.slice(0, LENGTH / 2)}-${letters.slice(LENGTH / 2)}` : letters;
}

/** Eight letters of the code's alphabet: worth asking the server about. */
export function isWhole(code: string): boolean {
  return shapeCode(code).replace("-", "").length === LENGTH;
}

export type DeviceKind = Schemas["DeviceKind"];

/** "the chorus app": what kind of thing asks, as a person says it. */
export function kindWords(kind: DeviceKind): string {
  switch (kind) {
    case "chorus_app":
      return "the chorus app";
    case "subsonic_app":
      return "a Subsonic music app";
    case "scrobbler":
      return "a scrobbler";
    case "capture":
      return "the capture plugin";
    case "jellyfin_app":
      return "a Jellyfin app";
    case "server":
      return "another server";
  }
}

/** "just now", "40 seconds ago", "3 minutes ago". */
export function agoWords(seconds: number): string {
  if (seconds < 10) return "just now";
  if (seconds < 90) return `${String(Math.round(seconds))} seconds ago`;
  const minutes = Math.round(seconds / 60);
  return minutes === 1 ? "a minute ago" : `${String(minutes)} minutes ago`;
}

/** "9:05" left on the code. */
export function leftClock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${String(Math.floor(s / 60))}:${String(s % 60).padStart(2, "0")}`;
}

/**
 * Where the request came from, so the person can tell it is their own device: this computer, the
 * home network, or an address on the internet. Behind a reverse proxy the server sees the proxy's
 * address, which reads as "this computer" or the home network; the address is always shown too.
 */
export function placeWords(address: string | null | undefined): string {
  if (address === null || address === undefined || address === "") return "an address the server could not see";
  const a = address.replace(/^::ffff:/i, "");
  if (a === "::1" || a.startsWith("127.")) return `this computer (${a})`;
  const [first = 0, second = 0] = a.split(".").map(Number);
  const home = first === 10 || (first === 192 && second === 168) || (first === 172 && second >= 16 && second <= 31) || /^f[cd]/i.test(a) || /^fe80:/i.test(a);
  return home ? `your own network (${a})` : `the internet address ${a}`;
}

/** What went wrong, in words: the server's own text is kept as the detail. `said` is missing where something in front
    of chorus answered instead. */
export function refusalWords(status: number, said: string | undefined): string {
  switch (status) {
    case 401:
      return "You were signed out. Reload the page and sign in again.";
    case 403:
      return "This page must be opened in a browser that is signed in to chorus, not from an app.";
    case 404:
      return "No device is waiting with this code. Check the letters on the device; a code lasts ten minutes, so it may have run out. Start again on the device if it did.";
    case 409:
      return "This code was already approved or denied. Start again on the device for a new one.";
    case 429:
      if (said?.startsWith("too many wrong codes") === true) return "Too many wrong codes. Wait ten minutes, then check the code on the device.";
      return "Too many requests from here at once. Your code is fine: try again in a minute.";
    default:
      return said === undefined || said === "" ? `chorus answered ${String(status)}.` : said;
  }
}
