// What a row that names a song is (a listen, a playlist line, a like): the server's one answer,
// `SongIs`, read the same way by every list.
import type { Schemas } from "./api/client";
import type { Track } from "./data";
import { clock, provider } from "./format";
import { placed } from "./found";
import { notices } from "./notices.svelte";
import { menu, type Item } from "./ui/menu.svelte";

export type SongIs = Schemas["SongIs"];
type Offer = Schemas["RemoteHitDto"];

/** The track that plays it, sure or the best guess. */
export const trackOf = (s: SongIs | undefined): Track | undefined => (s?.kind === "sure" || s?.kind === "guess" ? s.track : undefined);

/** It is the best guess: a “?” says so. */
export const guessed = (s: SongIs | undefined): s is Extract<SongIs, { kind: "guess" }> => s?.kind === "guess";

/** Never looked up yet: worth asking about while it is on screen. */
export const unasked = (s: SongIs | undefined): boolean => s === undefined || (s.kind === "unknown" && (s.lookup ?? null) === null);

/** What a playlist or a listen calls its song. */
interface Asked { title?: string | null; artist?: string | null }

const said = (o: Offer): string => [o.title, o.artists.join(", "), provider(o.provider), clock(o.duration_ms)].filter((x) => x !== "").join(" · ");

/** The “?” of a guess at what `asked` names: “it's right”, or one of the other rows, each answer given to
 *  `answer` (which links or matches it, so the next view is sure). */
export function chooseGuess(e: MouseEvent, s: Extract<SongIs, { kind: "guess" }>, asked: Asked, answer: (t: Track) => Promise<void>): void {
  const take = (o: Offer): void => {
    const hit = o.hit;
    if (hit !== null && hit !== undefined) notices.attempt((async () => { await answer(await placed(hit)); })());
  };
  const items: Item[] = [
    { label: `It’s right: ${s.track.title}`, icon: "check", act: () => { notices.attempt(answer(s.track)); } },
    // The guess itself is the first row: it is the one above.
    ...s.others.slice(1).map((o): Item => ({ label: said(o), act: () => { take(o); } })),
  ];
  const by = asked.artist ?? "";
  menu.open(e, items, `Which song is “${asked.title ?? ""}”${by === "" ? "" : ` by ${by}`}?`);
}
