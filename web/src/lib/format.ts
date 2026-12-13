import type { Track } from "./data";

export { clock } from "./view";

/** "33 minutes", "5 hours". */
export function span(ms: number): string {
  const minutes = Math.round(ms / 60_000);
  if (minutes < 60) return count(minutes, "minute");
  return count(Math.round(minutes / 60), "hour");
}

export function count(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`;
}

const PROVIDERS = { ytmusic: "YouTube Music", youtube: "YouTube", soundcloud: "SoundCloud", bandcamp: "Bandcamp" };

export function provider(id: keyof typeof PROVIDERS): string {
  return PROVIDERS[id];
}

/** "FLAC", "Opus 160", or the stream's source. */
export function format(t: Track): string {
  if (t.streamed !== null && t.streamed !== undefined) return PROVIDERS[t.streamed];
  const name = t.codec.length <= 4 ? t.codec.toUpperCase() : t.codec.charAt(0).toUpperCase() + t.codec.slice(1);
  const lossless = ["flac", "alac", "wav", "aiff", "wavpack", "ape"].includes(t.codec);
  const rate = t.bitrate_kbps;
  return lossless || rate === null || rate === undefined || rate === 0 ? name : `${name} ${String(rate)}`;
}

/** "Today", "Yesterday", "Thursday", "3 December". */
export function day(at: number, now = Date.now()): string {
  const start = (t: number): number => new Date(t).setHours(0, 0, 0, 0);
  const days = Math.round((start(now) - start(at)) / 86_400_000);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  const d = new Date(at);
  if (days < 7) return d.toLocaleDateString("en", { weekday: "long" });
  const sameYear = d.getFullYear() === new Date(now).getFullYear();
  return d.toLocaleDateString("en", { day: "numeric", month: "long", ...(sameYear ? {} : { year: "numeric" }) });
}
