import type { Track } from "./data";

export { clock } from "./view.ts";

/** Up to here the minutes of the hours are told: of an album they matter, of days of music they don't. */
const EXACT_MINUTES = 10 * 60;

/** "33 minutes", "1 h 15 min", "24 hours". */
export function span(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 60) return count(minutes, "minute");
  if (minutes < EXACT_MINUTES) return minutes % 60 === 0 ? count(minutes / 60, "hour") : `${String(Math.floor(minutes / 60))} h ${String(minutes % 60)} min`;
  return count(Math.round(minutes / 60), "hour");
}

/** "512 KB", "3.4 GB", "1.2 TB" (powers of 1000, as disks are sold). */
export function size(bytes: number): string {
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let n = bytes;
  let unit = 0;
  while (n >= 1000 && unit < units.length - 1) {
    n /= 1000;
    unit += 1;
  }
  return `${n.toLocaleString(undefined, { maximumFractionDigits: n < 10 && unit > 0 ? 1 : 0 })} ${units[unit] ?? ""}`;
}

/** "for 3 days", "for 5 hours": how long something has been going since `at`. */
export function since(at: number, now = Date.now()): string {
  const ms = Math.max(now - at, 0);
  if (ms < 86_400_000) return span(ms);
  return count(Math.floor(ms / 86_400_000), "day");
}

export function count(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

const PROVIDERS = { ytmusic: "YouTube Music", youtube: "YouTube", soundcloud: "SoundCloud", bandcamp: "Bandcamp" };

export function provider(id: keyof typeof PROVIDERS): string {
  return PROVIDERS[id];
}

/** "FLAC", "Opus 160": how a song sounds, whether its file is here or it streams. */
export function format(t: Track): string {
  const name = t.codec.length <= 4 ? t.codec.toUpperCase() : t.codec.charAt(0).toUpperCase() + t.codec.slice(1);
  const lossless = LOSSLESS.has(t.codec);
  const rate = t.bitrate_kbps;
  return lossless || rate === null || rate === undefined || rate === 0 ? name : `${name} ${String(rate)}`;
}

/** Where a song streams from, when no file of it is here. */
export function streams(t: Track): string | undefined {
  return t.streamed === null || t.streamed === undefined ? undefined : PROVIDERS[t.streamed];
}

/** The format with its source: "AAC 256 · YouTube Music". A stream's codec is the provider's
 * usual one until it first plays (`codec_known`), so until then only the source is said. */
export function formatFrom(t: Track): string {
  const from = streams(t);
  if (from === undefined) return format(t);
  return t.codec_known === false ? from : `${format(t)} · ${from}`;
}

/** Where a song list comes from, named as people know it. */
export function source(from: string): string {
  const names: Record<string, string> = {
    ours: "your library", catalogue: "the catalogue file", musicbrainz: "MusicBrainz",
    ytmusic: "YouTube Music", youtube: "YouTube", soundcloud: "SoundCloud", bandcamp: "Bandcamp",
  };
  return names[from] ?? from;
}

/** The midnight a moment's day began with, here. */
export const dayStart = (at: number): number => new Date(at).setHours(0, 0, 0, 0);

/** "3 December", with the year when it isn't this one: a day to come, too. */
export function date(at: number, now = Date.now()): string {
  const d = new Date(at);
  const sameYear = d.getFullYear() === new Date(now).getFullYear();
  return d.toLocaleDateString("en-GB", { day: "numeric", month: "long", ...(sameYear ? {} : { year: "numeric" }) });
}

/** "Today", "Yesterday", "Thursday", "3 December". */
export function day(at: number, now = Date.now()): string {
  const days = Math.round((dayStart(now) - dayStart(at)) / 86_400_000);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 7) return new Date(at).toLocaleDateString("en", { weekday: "long" });
  return date(at, now);
}

/** "Played 23 times, first on 4 May 2019, last yesterday". */
export function playedLine(plays: number, first: number, last: number, now = Date.now()): string {
  const on = (at: number): string => {
    const days = Math.round((dayStart(now) - dayStart(at)) / 86_400_000);
    if (days <= 1) return days === 1 ? "yesterday" : "today";
    const d = new Date(at);
    const sameYear = d.getFullYear() === new Date(now).getFullYear();
    return `on ${d.toLocaleDateString("en-GB", { day: "numeric", month: "long", ...(sameYear ? {} : { year: "numeric" }) })}`;
  };
  if (plays === 0) return "Not played yet";
  if (plays === 1) return `Played once, ${on(first)}`;
  const often = `Played ${plays.toLocaleString("en")} times`;
  return on(first) === on(last) ? `${often}, all ${on(first)}` : `${often}, first ${on(first)}, last ${on(last)}`;
}

/** A release's own date as text: "20 Dec", or what it says when it names no day. */
export function released(date: string | null | undefined): string | undefined {
  if (date === null || date === undefined || !/^\d{4}-\d\d-\d\d$/.test(date)) return date ?? undefined;
  return new Date(`${date}T00:00:00Z`).toLocaleDateString("en-GB", { day: "numeric", month: "short", timeZone: "UTC" });
}

/** "today", "yesterday", "5 days ago", "8 months ago". */
export function ago(at: number, now = Date.now()): string {
  const days = Math.floor((now - at) / 86_400_000);
  const near = day(at, now).toLowerCase();
  if (near === "today" || near === "yesterday") return near;
  if (days < 14) return `${count(Math.max(days, 2), "day")} ago`;
  if (days < 60) return `${count(Math.floor(days / 7), "week")} ago`;
  if (days < 730) return `${count(Math.floor(days / 30.4), "month")} ago`;
  return `${count(Math.floor(days / 365), "year")} ago`;
}

/** A name of the API's in words: "a_cappella" as "a cappella". Two of them aren't spelt by their spaces. */
export function spelt(id: string): string {
  if (id === "re_recording") return "re-recording";
  return id.replaceAll("_", " ").replace(/^dj\b/, "DJ");
}

/** What stands in a picture's place: the name's first letter or digit, whatever signs come before it. */
export const initial = (name: string): string => (/[\p{L}\p{N}]/u.exec(name)?.[0] ?? "♪").toUpperCase();

const LOSSLESS: ReadonlySet<string> = new Set(["flac", "alac", "wav", "aiff", "wavpack", "ape", "tta", "pcm", "truehd", "dts_hd_ma", "dsd", "wma_lossless"]);
/** It is here as a file that lost sound when it was made. What only streams is no file. */
export const lossy = (t: { codec: string; streamed?: string | null | undefined }): boolean => (t.streamed ?? null) === null && !LOSSLESS.has(t.codec);
