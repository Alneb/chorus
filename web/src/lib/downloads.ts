// Owning streamed songs: the server fetches them into the library as files (the Downloads page).
import { api, type Schemas } from "./api/client";
import { curation } from "./curation.svelte";
import { must, type Track } from "./data";
import { count } from "./format";
import { notices } from "./notices.svelte";

type Format = Schemas["DownloadFormat"];

/** Those of these songs somebody could own: streamed, not here as a file. */
export const ownable = (tracks: readonly Track[]): Track[] => (curation.allowed ? tracks.filter((t) => t.streamed !== null && t.streamed !== undefined) : []);

/** Ask for these songs' files, made as `format` (left out: the server's setting). */
export async function download(tracks: readonly Track[], format?: Format): Promise<void> {
  const { waiting } = must(await api.POST("/api/downloads", { body: { recordings: tracks.map((t) => t.recording), format } }));
  notices.say(waiting === 0 ? "On the way already." : `Downloading ${count(waiting, "song")} into the library. See Downloads.`);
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

export const STATES: Record<Schemas["DownloadStateDto"], string> = {
  waiting: "Waiting", filed: "Downloaded, being added", done: "In the library", failed: "Failed",
};

export const STEPS: Record<Schemas["DownloadStepDto"], string> = {
  resolving: "Asking the service where the audio is",
  fetching: "Downloading",
  converting: "Converting",
  filing: "Tagging and filing",
};

/** Each format with what it costs (docs/design/DISCOVERY.md §7, "Formats"). */
export const FORMATS: Record<Format, { name: string; cost: string }> = {
  original: { name: "Best available (as the service sends it)", cost: "Never re-encoded, so nothing is lost: Opus from YouTube Music and YouTube, AAC from SoundCloud, MP3 from Bandcamp." },
  opus: { name: "Opus", cost: "Small and good. Kept as it is when the stream is Opus (YouTube Music, YouTube); other streams are re-encoded at 160 kbps, which loses a little and takes the server a few seconds." },
  m4a: { name: "M4A (AAC)", cost: "Plays on every Apple device. Streams that are not AAC are re-encoded at 256 kbps: a little loss, bigger files." },
  mp3: { name: "MP3", cost: "For old players. Re-encoded at 320 kbps unless the stream is MP3: some loss and the biggest files." },
};
