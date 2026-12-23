// What the listens say: the last albums, the week, the days.
import { api, type Schemas } from "./api/client";
import { changes } from "./changes.svelte";
import { heardAlbums, must, recentListens, type HeardAlbum, type Track } from "./data";
import { day } from "./format";
import type { Offer } from "./notices.svelte";

type Listen = Schemas["ListenDto"];

const HALF_A_YEAR = 182 * 86_400_000;

/** Favourites by plays that nobody has put on for half a year. */
export async function missed(): Promise<HeardAlbum[]> {
  const before = Date.now() - HALF_A_YEAR;
  return (await heardAlbums("ever")).filter((h) => h.plays > 2 && h.last_at < before).slice(0, 24);
}

export interface Week { days: { name: string; songs: number }[]; total: number; most: string | undefined; whole: boolean }

export async function week(): Promise<Week> {
  const listens = await recentListens();
  const today = new Date().setHours(0, 0, 0, 0);
  const starts = Array.from({ length: 7 }, (_, i) => {
    const d = new Date(today);
    d.setDate(d.getDate() - 6 + i);
    return d.getTime();
  });
  const from = starts[0] ?? today;
  const recent = listens.filter((l) => l.at >= from);
  const days = starts.map((start, i) => ({
    name: new Date(start).toLocaleDateString("en", { weekday: "short" }),
    songs: recent.filter((l) => l.at >= start && l.at < (starts[i + 1] ?? Infinity)).length,
  }));
  const artists = new Map<string, number>();
  for (const l of recent) artists.set(l.artist, (artists.get(l.artist) ?? 0) + 1);
  const most = [...artists].sort((a, b) => b[1] - a[1])[0]?.[0];
  return { days, total: recent.length, most, whole: listens.length < 500 || recent.length < listens.length };
}

export function days(listens: readonly Listen[], now = Date.now()): [string, Listen[]][] {
  const out = new Map<string, Listen[]>();
  for (const l of listens) {
    const name = day(l.at, now);
    const of = out.get(name);
    if (of === undefined) out.set(name, [l]);
    else of.push(l);
  }
  return [...out];
}

/** A person says which song a text is: every listen with it follows. How many those are. */
export async function linkText(key: string, recording: Schemas["RecordingUid"]): Promise<number> {
  const { listens } = must(await api.PUT("/api/listens/links/{key}", { params: { path: { key } }, body: { recording } }));
  changes.saw("history");
  return listens;
}

/** What to offer beside a best guess that plays: a yes keeps it for every listen with this text. */
export const itIsRight = (key: string, guess: Track): Offer => ({ label: "It’s right", act: async () => { await linkText(key, guess.recording); } });

/** Look a listen's text up at the stream sources. A sure song is kept for every listen with it; else
 *  the likeliest rows, the best first. */
export async function identify(key: string): Promise<Schemas["EntryFound"]> {
  const found = must(await api.POST("/api/listens/links/{key}/find", { params: { path: { key } } }));
  if (found.outcome === "found") changes.saw("history");
  return found;
}
