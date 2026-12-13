// Words and small rules for the pages that correct the library.
import type { Schemas } from "./api/client";
import { album, group, profile, recording } from "./data";
import { clock } from "./format";
import { href } from "./router.svelte";

export type Ref = Schemas["LibraryRef"];
export type Kind = Ref["kind"];

export const KINDS: Record<Kind, string> = { recording: "song", release: "edition", release_group: "album", artist: "artist" };

/** "free_lossless" as "Free lossless". */
export function words(id: string): string {
  const text = id.replaceAll("_", " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
}

const SOURCES: Partial<Record<Schemas["Source"], string>> = {
  user: "Set here", file_tag: "The file's tags", file_path: "The file's name", sidecar: "A file beside it", audio: "The sound itself", cd: "The CD",
  musicbrainz: "MusicBrainz", itunes: "iTunes", acoustid: "AcoustID", listenbrainz: "ListenBrainz", lastfm: "Last.fm", ytmusic: "YouTube Music", youtube: "YouTube",
  soundcloud: "SoundCloud", lrclib: "LRCLIB", coverart_archive: "Cover Art Archive", inferred: "Worked out from the rest", auto: "chorus",
};
export const source = (s: Schemas["Source"]): string => SOURCES[s] ?? words(s);

export function evidence(e: Schemas["Evidence"]): string {
  switch (e.kind) {
    case "mbid": return "same MusicBrainz id";
    case "isrc": return `same ISRC ${e.value}`;
    case "barcode": return `same barcode ${e.value}`;
    case "text": return `same name “${e.core}”`;
    case "duration": return e.delta_ms === 0 ? "same length" : `lengths ${(Math.abs(e.delta_ms) / 1000).toFixed(1)} s apart`;
    case "shared_recordings": return `${String(e.count)} songs in common`;
    case "edition_word": return "one names itself an edition";
    case "same_folder": return `both in ${e.folder}`;
    case "tracks": return `${String(e.agreeing)} of ${String(e.of)} songs agree`;
    case "user": return "somebody said so";
    case "download": return "its file was made from its stream";
    case "claim": return `${source(e.source)} says ${e.value}`;
  }
}

const EVENTS: Partial<Record<Schemas["EventKind"], string>> = {
  merge: "Made one of two", split: "Split off", separate: "Kept apart", rename: "Renamed", relink: "Linked listens", set_override: "Changed by hand", link_source: "Linked to a source",
  credit_rule: "Set how artists are read", setting: "Changed a server setting", library_dir: "Changed a music folder", tag_write: "Wrote tags", file_move: "Moved a file",
};
export const event = (k: Schemas["EventKind"]): string => EVENTS[k] ?? words(k);

/** What a reference is called and where it is shown. One merged into another is gone. */
export async function named(ref: Ref): Promise<{ name: string; to: string }> {
  switch (ref.kind) {
    case "recording": return { name: (await recording(ref.id)).title, to: href({ page: "song", id: ref.id }) };
    case "release": return { name: (await album(ref.id)).album.name, to: href({ page: "album", id: ref.id }) };
    case "artist": return { name: (await profile(ref.id)).name, to: href({ page: "artist", id: ref.id }) };
    case "release_group": {
      const { group: g } = await group(ref.id);
      const to = g.default_edition;
      return { name: g.title, to: to === null || to === undefined ? "/albums" : href({ page: "album", id: to }) };
    }
  }
}

export function side(f: Schemas["SideFacts"]): string {
  const count = f.id.kind === "recording" ? "" : `${f.count.toLocaleString()} ${f.id.kind === "release" ? "songs" : f.id.kind === "artist" ? "albums" : "editions"}`;
  return [f.artist ?? "", f.year === null || f.year === undefined ? "" : String(f.year), f.duration_ms === null || f.duration_ms === undefined ? "" : clock(f.duration_ms), count, f.id.kind === "recording" ? f.albums.slice(0, 2).join(", ") : ""].filter((x) => x !== "").join(" · ");
}
