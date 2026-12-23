// A song's words as their listener set them: what a version is called, and how far its lines were moved.
import type { Schemas } from "./api/client";

type Version = Pick<Schemas["LyricsDto"], "kind" | "source" | "language">;

const KINDS: Record<Version["kind"], string> = { original: "Original", translation: "Translation", romanised: "In Latin letters" };
const FROM: Record<Version["source"], string> = {
  file: "the file beside the song",
  embedded: "the song's file",
  lrclib: "LRCLIB",
  musixmatch: "Musixmatch",
  genius: "Genius",
  netease: "NetEase",
  qq: "QQ Music",
  user: "you",
};

/** "Translation (es), from LRCLIB". */
export function versionName(v: Version): string {
  const language = v.language === null || v.language === undefined ? "" : ` (${v.language})`;
  return `${KINDS[v.kind]}${language}, from ${FROM[v.source]}`;
}

/** `[mm:ss.xxx]` or, for a word, `<mm:ss.xxx>`. */
function stamp(ms: number, [open, close]: readonly [string, string]): string {
  const at = Math.max(0, ms);
  const two = (n: number): string => String(n).padStart(2, "0");
  return `${open}${two(Math.floor(at / 60_000))}:${two(Math.floor(at / 1000) % 60)}.${String(at % 1000).padStart(3, "0")}${close}`;
}

/** The text of a version to go on writing from: what its listener wrote, else LRC, timed as they hear it. */
export function writable(v: Pick<Schemas["LyricsDto"], "content" | "offset_ms" | "text"> | undefined): string {
  if (v === undefined || v.content.type === "instrumental") return "";
  if (v.text !== undefined && v.text !== null) return v.text;
  if (v.content.type === "plain") return v.content.lines.join("\n");
  const at = (ms: number, marks: readonly [string, string]): string => stamp(ms - v.offset_ms, marks);
  return v.content.lines.map((l) => {
    const words = l.words ?? [];
    return at(l.at_ms, ["[", "]"]) + (words.length === 0 ? l.text : words.map((w) => at(w.at_ms, ["<", ">"]) + w.text).join(""));
  }).join("\n");
}

/** "0.5 s sooner"; positive offsets make the lines come sooner. */
export function moved(offset: number): string {
  if (offset === 0) return "As written";
  return `${String(Math.abs(offset) / 1000)} s ${offset > 0 ? "sooner" : "later"}`;
}
