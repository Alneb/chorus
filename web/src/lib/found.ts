// Songs listed on full album pages: playing and saving what isn't here yet.
import { api, type Schemas } from "./api/client";
import { changes } from "./changes.svelte";
import { learn, must, type Track } from "./data";
import { download, ownable } from "./downloads";
import { count } from "./format";
import { notices } from "./notices.svelte";
import { player } from "./player";
import type { Route } from "./router.svelte";

export type Listed = Schemas["FullTrackDto"];
export type Offer = Schemas["RemoteHitDto"];
/** An album or artist the library has no files for: a card that opens it in full. */
export interface FoundCard {
  to: Route;
  title: string;
  note: string;
  cover: string | null | undefined;
}

/** It is here as a file; one that only streams can still be downloaded. */
export const onFile = (t: Listed): boolean => t.play.kind === "ours" && (t.play.track.streamed === null || t.play.track.streamed === undefined);

/** Give a search row its place in the library. */
export async function placed(hit: string): Promise<Track> {
  const { track } = must(await api.POST("/api/discover/materialise", { body: { hit } }));
  learn([track]);
  return track;
}

/** The song when it is sure which one it is; else what the services have for it. */
export async function sure(t: Listed): Promise<{ track: Track } | Schemas["SongFound"]> {
  if (t.play.kind === "ours") return { track: t.play.track };
  if (t.play.kind === "hit") return { track: await placed(t.play.id) };
  const found = must(await api.POST("/api/discover/find", { body: { id: t.play.id } }));
  const hit = found.offers[0]?.hit;
  return found.outcome === "found" && hit !== null && hit !== undefined ? { track: await placed(hit) } : found;
}

/** The song to play: the one it surely is, else the best guess, with what else it could be. */
export async function best(t: Listed): Promise<{ track: Track; others: readonly Offer[] } | Schemas["SongFound"]> {
  const got = await sure(t);
  if ("track" in got) return { track: got.track, others: [] };
  const hit = got.offers[0]?.hit;
  return hit === null || hit === undefined ? got : { track: await placed(hit), others: got.offers };
}

let turn = 0;

/** Play a listed album: the first song at once, the others behind it as they get their place. */
export async function playListed(listed: readonly Listed[], shuffled = false, guessed?: (t: Listed, others: readonly Offer[]) => void): Promise<void> {
  const mine = ++turn;
  const tracks = shuffled ? listed.map((t) => ({ t, at: Math.random() })).sort((a, b) => a.at - b.at).map((x) => x.t) : listed;
  let begun = false;
  let left = 0;
  for (const t of tracks) {
    const got = await best(t).catch(() => undefined);
    // Another album was started meanwhile.
    if (mine !== turn) return;
    if (got !== undefined && "track" in got && got.others.length > 0) guessed?.(t, got.others);
    if (got === undefined || !("track" in got)) left++;
    else if (begun) player.enqueue([got.track.id]);
    else {
      player.play({ kind: "tracks" }, [got.track.id], 0);
      begun = true;
    }
  }
  if (left > 0) notices.say(begun ? `${count(left, "song")} of it couldn’t be found.` : "None of its songs could be found.");
}

export async function saveAlbum(at: string): Promise<void> {
  const s = must(await api.POST("/api/discover/save", { body: { at } }));
  changes.saw("library");
  if (s.left > 0) notices.say(`Saved. Looking for ${count(s.left, "more song")} in the background.`);
  else notices.say("Saved. It’s under Albums, Saved.");
}

/** Save an album and download every song of it that has a stream now, in one go (the owner,
 *  2026-12-13: "can we easily download whole albums?"). Songs still being looked for are said. */
export async function downloadAlbum(at: string, format?: Schemas["DownloadFormat"]): Promise<void> {
  const s = must(await api.POST("/api/discover/save", { body: { at } }));
  changes.saw("library");
  const later = s.left > 0 ? ` ${count(s.left, "song")} still being looked for: download them when they appear.` : "";
  if (s.album === null || s.album === undefined) {
    notices.say(`None of its songs has a stream yet.${later}`);
    return;
  }
  const { tracks } = must(await api.GET("/api/library/albums/{id}", { params: { path: { id: s.album } } }));
  const own = ownable(tracks);
  if (own.length > 0) await download(own, format);
  else notices.say(`All of it is here already.${later}`);
  if (own.length > 0 && later !== "") notices.say(later.trim());
}
