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

/** "0.5 s sooner"; positive offsets make the lines come sooner. */
export function moved(offset: number): string {
  if (offset === 0) return "As written";
  return `${String(Math.abs(offset) / 1000)} s ${offset > 0 ? "sooner" : "later"}`;
}
