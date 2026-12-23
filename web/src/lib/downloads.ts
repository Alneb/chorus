// Owning streamed songs: the server fetches them into the library as files (the Downloads page).
import { api, type Schemas } from "./api/client";
import { curation } from "./curation.svelte";
import { must, mustBeDone, type Track } from "./data";
import { downloading } from "./downloading.svelte";
import { count } from "./format";
import { notices } from "./notices.svelte";

type Format = Schemas["DownloadFormat"];

const streams = (t: Track): boolean => t.streamed !== null && t.streamed !== undefined;

/** Those of these songs somebody could own: streamed, not here as a file, and not on their way already. */
export const ownable = (tracks: readonly Track[]): Track[] =>
  curation.allowed && !downloading.readOnly ? tracks.filter((t) => streams(t) && !downloading.going.has(t.recording) && !downloading.came.has(t.recording)) : [];

/** Whether one of these songs is on its way into the library. */
export const coming = (tracks: readonly Track[]): boolean => curation.allowed && tracks.some((t) => streams(t) && downloading.going.has(t.recording));

/** Ask for these songs' files, made as `format` (left out: the server's setting). How many weren't on their way. */
export async function ask(tracks: readonly Track[], format?: Format): Promise<number> {
  const recordings = tracks.map((t) => t.recording);
  return (await downloading.asking(recordings, api.POST("/api/downloads", { body: { recordings, format: format ?? null } }).then(must))).waiting;
}

/** The same, and say so. */
export async function download(tracks: readonly Track[], format?: Format): Promise<void> {
  const waiting = await ask(tracks, format);
  notices.say(waiting === 0 ? "On the way already." : `The server is downloading ${count(waiting, "song")}. See Downloads.`);
}

/** Ask again for songs that failed or were taken off the list, in the format they had. */
export async function again(rows: readonly Schemas["DownloadDto"][]): Promise<void> {
  const byFormat = new Map<Format | undefined, Track[]>();
  for (const r of rows) {
    if (r.track === null || r.track === undefined) continue;
    const key = r.format ?? undefined;
    byFormat.set(key, [...(byFormat.get(key) ?? []), r.track]);
  }
  for (const [format, tracks] of byFormat) await download(tracks, format);
}

/** Take one song off the list; a file it already became stays. */
export async function forget(recording: Schemas["RecordingUid"]): Promise<void> {
  mustBeDone(await api.DELETE("/api/downloads/{id}", { params: { path: { id: recording } } }));
  downloading.read();
}

/** Take finished (`done`) or failed downloads off the list. */
export async function clear(state: "done" | "failed"): Promise<number> {
  const { waiting } = must(await api.POST("/api/downloads/clear", { body: { state } }));
  notices.say(waiting === 0 ? "Nothing to clear." : `Cleared ${count(waiting, "download")}.`);
  return waiting;
}

export const FORMAT_ORDER: readonly Format[] = ["original", "opus", "m4a", "mp3"];

export const STATES: Record<Schemas["DownloadStateDto"], string> = {
  waiting: "Waiting", filed: "Downloaded, being added", done: "In the library", failed: "Failed",
};

export const STEPS: Record<Schemas["DownloadStepDto"], string> = {
  resolving: "Asking the service where the audio is",
  fetching: "Downloading",
  converting: "Converting",
  filing: "Tagging and filing",
};

/** A format's name and cost; an unset one is the server default (`original`). */
export function formatOf(format?: Format | null): { name: string; cost: string } {
  return (format !== null && format !== undefined ? FORMATS[format] : undefined) ?? FORMATS.original;
}

/** A row's format as shown: its name, or “Server default” when it follows the setting. */
export function formatLabel(format?: Format | null): string {
  return format === null || format === undefined ? "Server default" : formatOf(format).name;
}

/** Each format with what it costs (docs/design/DISCOVERY.md §7, "Formats"). */
export const FORMATS: Record<Format, { name: string; cost: string }> = {
  original: { name: "Best available (as the service sends it)", cost: "Never re-encoded, so nothing is lost: Opus from YouTube Music and YouTube, AAC from SoundCloud, MP3 from Bandcamp." },
  opus: { name: "Opus", cost: "Small and good. Kept as it is when the stream is Opus (YouTube Music, YouTube); other streams are re-encoded at 160 kbps, which loses a little and takes the server a few seconds." },
  m4a: { name: "M4A (AAC)", cost: "Plays on every Apple device. Streams that are not AAC are re-encoded at 256 kbps: a little loss, bigger files." },
  mp3: { name: "MP3", cost: "For old players. Re-encoded at 320 kbps unless the stream is MP3: some loss and the biggest files." },
};
