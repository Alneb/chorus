// Which of the files somebody chose or dropped are sent, in what order, and what goes beside what. Without any
// asking of the server, so it is tested by itself; `uploading.svelte.ts` sends them.

import { unpacked, type Music } from "./zip.ts";

/** A file with the folder it was in: "" for one that was chosen by itself. */
export interface Chosen {
  file: Music;
  folder: string;
}

export interface Group {
  folder: string;
  songs: Music[];
  /** Each with the song it goes beside. */
  beside: { file: Music; song: Music }[];
}

const SONGS = new Set(["flac", "mp3", "ogg", "oga", "opus", "m4a", "mp4", "aac", "wav", "aif", "aiff", "wv", "ape", "mpc", "spx"]);
const COMPANIONS = new Set(["lrc", "elrc", "srt", "ttml", "txt", "cue", "log"]);
const PICTURES = new Set(["jpg", "jpeg", "png"]);
/** What a cover is called, the best first. */
const COVERS = ["cover", "folder", "front", "album"];

function parts(name: string): [string, string] {
  const dot = name.lastIndexOf(".");
  return dot < 0 ? [name.toLowerCase(), ""] : [name.slice(0, dot).toLowerCase(), name.slice(dot + 1).toLowerCase()];
}
const stem = (f: Music): string => parts(f.name)[0];
const ending = (f: Music): string => parts(f.name)[1];

/** The picture that is the album's cover: by its name, or the only one there. */
function cover(files: readonly Music[]): Music | undefined {
  const pictures = files.filter((f) => PICTURES.has(ending(f)));
  const named = COVERS.map((c) => pictures.find((f) => stem(f) === c)).find((f) => f !== undefined);
  return named ?? (pictures.length === 1 ? pictures[0] : undefined);
}

/** The files by folder, each folder's songs in the order of their names; `left`: how many are of no use. */
export function sorted(chosen: readonly Chosen[]): { groups: Group[]; left: number } {
  const folders = new Map<string, Music[]>();
  for (const { file, folder } of chosen) folders.set(folder, [...(folders.get(folder) ?? []), file]);
  const groups: Group[] = [];
  let used = 0;
  for (const [folder, files] of folders) {
    const songs = files.filter((f) => SONGS.has(ending(f)) && f.size > 0).sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
    const [first] = songs;
    if (first === undefined) continue;
    const beside: Group["beside"] = [];
    for (const file of files.filter((f) => COMPANIONS.has(ending(f)) && f.size > 0)) {
      const own = songs.find((s) => stem(s) === stem(file));
      // A sheet or a log is of the whole folder; a text of no song is any note.
      const song = own ?? (ending(file) === "log" || (ending(file) === "cue" && songs.length === 1) ? first : undefined);
      if (song !== undefined) beside.push({ file, song });
    }
    // Songs chosen one by one may be of many albums: a picture among them says of none whose it is.
    const picture = folder === "" ? undefined : cover(files);
    if (picture !== undefined) beside.push({ file: picture, song: first });
    groups.push({ folder, songs, beside });
    used += songs.length + beside.length;
  }
  return { groups, left: chosen.length - used };
}

/** The files of a file field; one for folders says where each was. */
export function picked(files: Iterable<File>): Chosen[] {
  return [...files].filter((f) => !f.name.startsWith(".")).map((file) => ({ file, folder: file.webkitRelativePath.split("/").slice(0, -1).join("/") }));
}

async function entries(folder: FileSystemDirectoryEntry): Promise<FileSystemEntry[]> {
  const reader = folder.createReader();
  const all: FileSystemEntry[] = [];
  for (;;) {
    // It gives a hundred at a time.
    const some = await new Promise<FileSystemEntry[]>((ok, no) => { reader.readEntries(ok, no); });
    if (some.length === 0) return all;
    all.push(...some);
  }
}

const isFolder = (e: FileSystemEntry): e is FileSystemDirectoryEntry => e.isDirectory;
const isFile = (e: FileSystemEntry): e is FileSystemFileEntry => e.isFile;

async function within(entry: FileSystemEntry, folder: string): Promise<Chosen[]> {
  if (entry.name.startsWith(".")) return [];
  if (isFolder(entry)) {
    const all = await entries(entry);
    return (await Promise.all(all.map((e) => within(e, entry.fullPath)))).flat();
  }
  if (!isFile(entry)) return [];
  const file = await new Promise<File>((ok, no) => { entry.file(ok, no); });
  return [{ file, folder }];
}

/** What was dropped, folders with all that is in them. Called while the drop is handled: later it is empty. */
export async function dropped(data: DataTransfer): Promise<Chosen[]> {
  const given = [...data.items].map((i) => i.webkitGetAsEntry()).filter((e) => e !== null);
  if (given.length === 0) return picked(data.files);
  return (await Promise.all(given.map((e) => within(e, "")))).flat();
}

const isZip = (f: Music): f is File => f instanceof File && ending(f) === "zip";

/** With the files of each ZIP archive in its place. `why`: what became of one that can't be read. */
export async function opened(chosen: readonly Chosen[]): Promise<{ files: Chosen[]; why: string | undefined }> {
  let why: string | undefined;
  const files = await Promise.all(chosen.map(async ({ file, folder }): Promise<Chosen[]> => {
    if (!isZip(file)) return [{ file, folder }];
    try {
      // Named by the archive, so that its songs and its cover are one album.
      return (await unpacked(file)).map((f) => ({ file: f, folder: [folder, file.name, f.folder].filter((p) => p !== "").join("/") }));
    } catch (e) {
      why = `${file.name}: ${e instanceof Error ? e.message : "it can’t be read."}`;
      return [];
    }
  }));
  return { files: files.flat(), why };
}
