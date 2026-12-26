// Words and small rules for the pages that correct the library.
import { api, type Schemas } from "./api/client";
import { album, genres, group, hiddenGenres, must, profile, recording } from "./data";
import { clock, count, provider, spelt } from "./format";
import type { Known } from "./questions";
import { href } from "./router.svelte";

export type Ref = Schemas["LibraryRef"];
export type Kind = Ref["kind"];

export const KINDS: Record<Kind, string> = { recording: "song", release: "edition", release_group: "album", artist: "artist", genre: "genre" };

/** "free_lossless" as "Free lossless". */
export function words(id: string): string {
  const text = spelt(id);
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** What a tag is called, where its own name says too little. */
const TAG_NAMES: Partial<Record<Schemas["TagField"], string>> = { cover: "The album’s cover", artists: "Each artist", catalog_number: "Catalogue number", isrc: "ISRC", mixer: "Mixing engineer", dj_mixer: "DJ who mixed it", track_gain: "Loudness of the song", track_peak: "Loudest moment of the song", album_gain: "Loudness of the album", album_peak: "Loudest moment of the album", recording_mbid: "MusicBrainz song", release_mbid: "MusicBrainz edition", release_group_mbid: "MusicBrainz album", artist_mbids: "MusicBrainz artists", album_artist_mbids: "MusicBrainz album artists", chorus_recording: "chorus’s own id" };
export const tagName = (t: Schemas["TagField"]): string => TAG_NAMES[t] ?? words(t);

/** "A; B; C" as a credit, printed "A, B & C". */
export function credits(text: string): Schemas["CreditPartIn"][] {
  const names = text.split(";").map((n) => n.trim()).filter((n) => n !== "");
  return names.map((name, i) => ({ name, join: i === names.length - 1 ? "" : i === names.length - 2 ? " & " : ", " }));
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
    case "isrc": return `same recording code ${e.value}`;
    case "same_album": return "on one album, one of them without a number of its own";
    case "album_title": return "on an album of the same name";
    case "single": return "one of them is a single or an upload of its own";
    case "compilation": return "one of them is from a compilation";
    case "live_album": return "only one of them is from a live album";
    case "barcode": return `same barcode ${e.value}`;
    case "text": return `same name “${e.core}”`;
    case "duration": return e.delta_ms === 0 ? "same length" : `lengths ${(Math.abs(e.delta_ms) / 1000).toFixed(1)} s apart`;
    case "shared_recordings": return `${String(e.count)} songs in common`;
    case "edition_word": return "one names itself an edition";
    case "same_folder": return `both in ${e.folder}`;
    case "tracks": return `${String(e.agreeing)} of ${String(e.of)} songs agree`;
    case "user": return "somebody said so";
    case "download": return "its file was made from its stream";
    case "same_cover": return "the same name and the same cover";
    case "claim": return `${source(e.source)} says ${e.value}`;
  }
}

const EVENTS: Partial<Record<Schemas["EventKind"], string>> = {
  merge: "Made one of two", split: "Split off", separate: "Kept apart", rename: "Renamed", relink: "Linked listens", set_override: "Changed by hand", link_source: "Linked to a source",
  credit_rule: "Set how artists are read", setting: "Changed a server setting", library_dir: "Changed a music folder", tag_write: "Wrote tags", file_move: "Moved a file",
};
export const event = (k: Schemas["EventKind"]): string => EVENTS[k] ?? words(k);

/** A source's own record, asked now. */
export const recordOf = async ({ source: from, kind, external_id }: Schemas["RecordRefDto"]): Promise<Schemas["RecordDto"]> =>
  must(await api.GET("/api/metadata/records/{source}/{kind}/{external_id}", { params: { path: { source: from, kind, external_id } } }));

/** A genre as a curator sees it, hidden or not. */
export async function genreOf(id: Schemas["GenreUid"]): Promise<Schemas["GenreDto"] & { hidden: boolean }> {
  const shown = (await genres()).find((g) => g.id === id);
  if (shown !== undefined) return { ...shown, hidden: false };
  const hidden = (await hiddenGenres()).find((g) => g.id === id);
  if (hidden === undefined) throw new Error("No song has this genre any more.");
  return { ...hidden, hidden: true };
}

/** What a reference is called and where it is shown. One merged into another is gone. */
export async function named(ref: Ref): Promise<{ name: string; to: string }> {
  switch (ref.kind) {
    case "recording": return { name: (await recording(ref.id)).title, to: href({ page: "song", id: ref.id }) };
    case "release": return { name: (await album(ref.id)).album.name, to: href({ page: "album", id: ref.id }) };
    case "artist": return { name: (await profile(ref.id)).name, to: href({ page: "artist", id: ref.id }) };
    case "genre": {
      const g = await genreOf(ref.id);
      return { name: g.name, to: g.hidden ? "/genres" : href({ page: "genre", id: ref.id }) };
    }
    case "release_group": {
      const { group: g } = await group(ref.id);
      const to = g.default_edition;
      return { name: g.title, to: to === null || to === undefined ? "/albums" : href({ page: "album", id: to }) };
    }
  }
}

const text = (v: string | number | null | undefined): string => (v === null || v === undefined ? "" : String(v));
/** "flac" as "FLAC", "vorbis" as "Vorbis". */
const codec = (c: string): string => (c.length <= 4 ? c.toUpperCase() : words(c));

/** Where one of our own comes from: the files here, or the service it streams from. */
export function origin(it: Schemas["SideFacts"]): string {
  const from = it.provider;
  if (from === "ytmusic" || from === "youtube" || from === "soundcloud" || from === "bandcamp") return `Streams from ${provider(from)}`;
  return typeof it.folder !== "string" ? "" : it.id.kind === "recording" ? "Your file" : "Your files";
}

/** What is known of one of our own, in words, to compare with the other side. */
export function knownOf(it: Schemas["SideFacts"]): Known {
  return {
    title: it.title, artist: text(it.artist), album: it.albums.join(", "), version: text(it.version), year: text(it.year),
    length: it.duration_ms === null || it.duration_ms === undefined ? "" : clock(it.duration_ms),
    songs: it.id.kind === "recording" ? "" : count(it.count, "song"),
    format: (it.codecs ?? []).map(codec).join(", "),
    from: origin(it),
    folder: text(it.folder), code: text(it.code), id: text(it.mbid),
  };
}

/** MusicBrainz's country: an ISO code, or one of its own for the world and Europe. */
export function where(code: string | null | undefined): string {
  if (code === null || code === undefined || code === "") return "";
  if (code === "XW") return "worldwide";
  if (code === "XE") return "Europe";
  return new Intl.DisplayNames("en", { type: "region", fallback: "code" }).of(code) ?? code;
}

/** A source's record beside one of ours: only what both can say (the year of its date, as ours). */
export function knownRecord(it: Schemas["ProposalDto"]): Known {
  return {
    title: text(it.title), artist: text(it.artist), year: text(it.date).slice(0, 4),
    songs: it.tracks === null || it.tracks === undefined ? "" : count(it.tracks, "song"),
    version: [text(it.format), where(it.country)].filter((x) => x !== "").join(", "),
  };
}

/** Services songs are played and downloaded from. Their names come along with a song; files aren't looked up there. */
const PLAYS: ReadonlySet<string> = new Set(["ytmusic", "youtube", "soundcloud", "bandcamp_stream", "mixcloud", "soulseck", "chorus_peer"]);
export const onlyPlays = (source: string): boolean => PLAYS.has(source);
