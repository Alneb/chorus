// What the listens say: the last albums, the week, the days.
import type { Schemas } from "./api/client";
import { album, recentListens, recording, type Album } from "./data";
import { day } from "./format";

type Listen = Schemas["ListenDto"];

/** The albums of the newest listens, each once. */
export async function lately(): Promise<Album[]> {
  const listens = await recentListens();
  const seen = new Set<string>();
  const recordings: Schemas["RecordingUid"][] = [];
  for (const l of listens) {
    const key = l.release ?? l.key;
    if (l.recording === null || l.recording === undefined || seen.has(key)) continue;
    seen.add(key);
    recordings.push(l.recording);
    if (recordings.length === 12) break;
  }
  const albums = await Promise.all(
    recordings.map(async (id) => {
      const edition = (await recording(id)).appearances[0]?.edition;
      return edition === undefined ? undefined : (await album(edition)).album;
    }).map((p) => p.catch(() => undefined)),
  );
  const once = new Map(albums.flatMap((a) => (a === undefined ? [] : [[a.id, a] as const])));
  return [...once.values()].slice(0, 6);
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

export function days(listens: readonly Listen[]): [string, Listen[]][] {
  const out = new Map<string, Listen[]>();
  for (const l of listens) {
    const name = day(l.at);
    const of = out.get(name);
    if (of === undefined) out.set(name, [l]);
    else of.push(l);
  }
  return [...out];
}
