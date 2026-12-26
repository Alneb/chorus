// Songs listed on full album pages: playing and saving what isn't here yet.
import { api, type Schemas } from "./api/client";
import { changes } from "./changes.svelte";
import { learn, messageOf, must, type Track } from "./data";
import { ask, ownable } from "./downloads";
import { count } from "./format";
import { notices } from "./notices.svelte";
import { player, type Source } from "./player";
import { begun } from "./player/latest";
import { parse, type Route } from "./router.svelte";
import { lost, unanswered } from "./trouble";

export type Listed = Schemas["FullTrackDto"];
export type Offer = Schemas["RemoteHitDto"];
/** An album or artist the library has no files for: a card that opens it in full. */
export interface FoundCard {
  to: Route;
  title: string;
  note: string;
  cover: string | null | undefined;
}

/** What the cards on screen said of albums and artists elsewhere: their page opens with it, while
 *  a service is asked for the rest. */
const pictured = new Map<string, FoundCard>();
export function remember(card: FoundCard): void {
  if (card.to.page === "found") pictured.set(card.to.at, card);
}
export const remembered = (at: string): FoundCard | undefined => pictured.get(at);

/** An artist to try, or one near another: their page here, else wherever they are. */
export const artistCard = (a: Schemas["DiscoverArtist"], note = ""): FoundCard => ({
  to: a.id === null || a.id === undefined ? { page: "found", what: "artist", at: `musicbrainz:${a.mbid}` } : { page: "artist", id: a.id },
  title: a.name,
  note,
  cover: a.picture_url,
});

/** One who is here has the library’s page. */
function page({ at, name }: Schemas["CreditedArtistDto"]): Route {
  const ours = parse(`/artist/${(at ?? "").replace(/^chorus:/, "")}`);
  return at?.startsWith("chorus:") === true && ours.page === "artist" ? ours : { page: "found", what: "artist", at: at ?? `name:${name}` };
}

/** The members of a band, and the bands of an artist, each with their page. */
export function bandOf(info: Schemas["InfoDto"]): [string, { name: string; to: Route }[]][] {
  const people = (who: readonly Schemas["CreditedArtistDto"][] | undefined): { name: string; to: Route }[] => (who ?? []).map((p) => ({ name: p.name, to: page(p) }));
  const all: [string, { name: string; to: Route }[]][] = [["Members", people(info.members)], ["Member of", people(info.member_of)]];
  return all.filter(([, who]) => who.length > 0);
}

/** What a near artist is to the one whose page it is on, where that is plain. */
export function nearness({ said, through = [] }: Schemas["RelatedArtistDto"]): string {
  const relation = said[0]?.relation;
  if (through.length > 0) return `Shares ${through.join(", ")}`;
  return relation === "shared_songs" ? "On the same songs" : "";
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

/** As [`best`]; when it can't be had, why, unless nobody has it. */
async function tried(t: Listed): Promise<{ track: Track; others: readonly Offer[] } | { why: string | undefined }> {
  try {
    const got = await best(t);
    if ("track" in got) return got;
    return { why: got.outcome === "no_provider" ? unanswered(got.why) : undefined };
  } catch (e) {
    return { why: messageOf(e) };
  }
}

interface Playing {
  /** The album, when it is here: what the queue says it plays from. */
  source?: Source;
  /** The song to begin with. */
  from?: number;
  shuffled?: boolean;
  guessed?: (t: Listed, others: readonly Offer[]) => void;
}

/**
 * Play a listed album, whole, from one of its songs. The songs that are known get their place at once
 * and play as one list; those still to be looked for join it where the album has them, as they are
 * found (owner, 2026-12-16: a song in the middle left out what is before it).
 */
export async function playListed(listed: readonly Listed[], { source = { kind: "tracks" }, from, shuffled = false, guessed }: Playing = {}): Promise<void> {
  let still = begun();
  const got: (Track | undefined)[] = listed.map(() => undefined);
  let left = 0;
  let why: string | undefined;
  const find = async (i: number): Promise<void> => {
    const t = listed[i];
    if (t === undefined) return;
    const found = await tried(t);
    if ("why" in found) {
      left++;
      why = found.why ?? why;
    } else {
      got[i] = found.track;
      if (found.others.length > 0 && still()) guessed?.(t, found.others);
    }
  };
  const slow = listed.flatMap((t, i) => (t.play.kind === "find" ? [i] : []));
  await Promise.all(listed.flatMap((t, i) => (t.play.kind === "find" ? [] : [find(i)])));
  // The song that was asked for begins, however long it takes to find; else the first there is.
  const begin = slow.filter((i) => (from !== undefined ? i === from : got.every((g) => g === undefined)));
  for (const i of begin) {
    if (from === undefined && got.some((g) => g !== undefined)) break;
    await find(i);
  }
  if (!still()) return;
  const known = got.flatMap((g, i) => (g === undefined ? [] : [{ id: g.id, i }]));
  if (known.length === 0) {
    notices.say(lost(1, 1, why));
    return;
  }
  const start = from === undefined ? 0 : known.findIndex((k) => k.i >= from);
  if (shuffled) player.shuffle(source, known.map((k) => k.id));
  else player.play(source, known.map((k) => k.id), Math.max(0, start));
  // The rest joins until another list is started.
  still = begun();
  for (const i of slow.filter((x) => got[x] === undefined && !begin.includes(x))) {
    await find(i);
    const track = got[i];
    if (!still()) return;
    if (track !== undefined && !(await join(got, i, track.id))) return;
  }
  if (left > 0) notices.say(lost(left, listed.length, why));
}

/** Every song of a list that can be had, each given its place: for the queue or a playlist. The known
 *  ones together, those still to be looked for one after the other. */
export async function gathered(listed: readonly Listed[]): Promise<Track[]> {
  const got: (Track | undefined)[] = listed.map(() => undefined);
  let why: string | undefined;
  const find = async (t: Listed, i: number): Promise<void> => {
    const found = await tried(t);
    if ("why" in found) why = found.why ?? why;
    else got[i] = found.track;
  };
  const slow = listed.filter((t) => t.play.kind === "find").length;
  if (slow > 0) notices.say(`Looking for ${count(slow, "song")}…`);
  await Promise.all(listed.flatMap((t, i) => (t.play.kind === "find" ? [] : [find(t, i)])));
  for (const [i, t] of listed.entries()) if (t.play.kind === "find") await find(t, i);
  const tracks = got.flatMap((t) => (t === undefined ? [] : [t]));
  const left = listed.length - tracks.length;
  if (left > 0) notices.say(lost(left, listed.length, why));
  return tracks;
}

/** Song `i` goes beside its nearest neighbour in the list that plays. `false`: that list is gone. */
async function join(got: readonly (Track | undefined)[], i: number, track: Track["id"]): Promise<boolean> {
  const before = got.slice(0, i).findLast((g) => g !== undefined);
  const beside = before ?? got.slice(i + 1).find((g) => g !== undefined);
  if (beside === undefined) return false;
  // The player may not have its new list yet.
  for (let tries = 0; tries < 10; tries++) {
    if (player.fill(track, beside.id, before !== undefined)) return true;
    await new Promise((done) => setTimeout(done, 300));
  }
  return false;
}

export async function saveAlbum(at: string): Promise<void> {
  const s = must(await api.POST("/api/discover/save", { body: { at } }));
  changes.saw("library");
  if (s.left > 0) notices.say(`Saved. Looking for ${count(s.left, "more song")} in the background.`);
  else notices.say("Saved. It’s under Albums, Saved.");
}

interface Fetched {
  /** Songs asked for now, and those still being looked for. */
  asked: number;
  left: number;
  /** None of its songs has a stream yet. */
  nothing: boolean;
}

/** Save an album and ask for the file of every song of it that has a stream now, in one go (the owner,
 *  2026-12-13: "can we easily download whole albums?"). */
export async function fetchAlbum(at: string, format?: Schemas["DownloadFormat"]): Promise<Fetched> {
  const { album, left } = must(await api.POST("/api/discover/save", { body: { at } }));
  changes.saw("library");
  if (album === null || album === undefined) return { asked: 0, left, nothing: true };
  const { tracks } = must(await api.GET("/api/library/albums/{id}", { params: { path: { id: album } } }));
  const own = ownable(tracks);
  return { asked: own.length === 0 ? 0 : await ask(own, format), left, nothing: false };
}

/** The same, and say what came of it: also the songs still being looked for. */
export async function downloadAlbum(at: string, format?: Schemas["DownloadFormat"]): Promise<void> {
  const { asked, left, nothing } = await fetchAlbum(at, format);
  const what = nothing ? "None of its songs has a stream yet." : asked === 0 ? "All of it is here or on its way." : `The server is downloading ${count(asked, "song")}. See Downloads.`;
  notices.say(left > 0 ? `${what} ${count(left, "song")} still being looked for: download them when they appear.` : what);
}
