// Owning streamed songs: the server fetches them into the library as files.
import { api, type Schemas } from "./api/client";
import { curation } from "./curation.svelte";
import { must, type Track } from "./data";
import { count } from "./format";
import { notices } from "./notices.svelte";

/** Those of these songs somebody could own: streamed, not here as a file. */
export const ownable = (tracks: readonly Track[]): Track[] => (curation.allowed ? tracks.filter((t) => t.streamed !== null && t.streamed !== undefined) : []);

export async function download(tracks: readonly Track[]): Promise<void> {
  const { waiting } = must(await api.POST("/api/downloads", { body: { recordings: tracks.map((t) => t.recording) } }));
  notices.say(waiting === 0 ? "On the way already." : `Downloading ${count(waiting, "song")} into the library. See Tidy up.`);
}

export const STATES: Record<Schemas["DownloadStateDto"], string> = {
  waiting: "Waiting", filed: "Downloaded, being added", done: "In the library", failed: "Failed",
};
