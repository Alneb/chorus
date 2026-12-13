// What can be done with songs, the same in every menu.
import { drop, ruleFor, rules, WISHES, wish, type Target as RuleTarget, type Wish } from "../copyRules";
import { changes } from "../changes.svelte";
import { curation } from "../curation.svelte";
import { playlists, type Track } from "../data";
import { download, ownable } from "../downloads";
import { count } from "../format";
import { marks, STARS, type Target } from "../marks.svelte";
import { notices } from "../notices.svelte";
import { player, type QueueEntry, type Shuffler } from "../player";
import { add, create, editable } from "../playlists";
import { router } from "../router.svelte";
import { ask } from "./ask.svelte";
import { menu, type Item } from "./menu.svelte";

/** Ask for a name and make a playlist, with these songs in it. */
export async function newPlaylist(tracks: readonly Track[] = []): Promise<void> {
  const name = await ask.name({ title: "New playlist", action: "Create", name: "My playlist" });
  if (name === undefined) return;
  const made = await create(name, tracks);
  if (tracks.length === 0) router.go({ page: "playlist", id: made.id });
}

async function choosePlaylist(e: MouseEvent, tracks: readonly Track[]): Promise<void> {
  const lists = (await playlists()).playlists.filter(editable);
  menu.open(e, [
    { label: "New playlist…", icon: "plus", act: () => { notices.attempt(newPlaylist(tracks)); } },
    ...lists.map((p): Item => ({ label: p.name, icon: "list", act: () => { notices.attempt(add(p, tracks)); } })),
  ]);
}

function chooseStars(e: MouseEvent, t: Target): void {
  const given = marks.stars(t);
  menu.open(e, [
    ...STARS.toReversed().map((n): Item => ({ label: count(n, "star"), checked: n === given, act: () => { marks.rate(t, n); } })),
    ...(given === undefined ? [] : [{ label: "No rating", act: () => { marks.rate(t, undefined); } }]),
  ]);
}

/** Which files of this artist or album play, when a song has several. */
async function chooseCopies(e: MouseEvent, target: RuleTarget): Promise<void> {
  const now = ruleFor(await rules(), target);
  const set = (w: Wish | undefined): void => {
    notices.attempt((async () => {
      if (w !== undefined) await wish(target, w);
      else if (now !== undefined) await drop(now);
      changes.saw("library");
    })());
  };
  menu.open(e, [
    { label: "As for everything else", checked: now === undefined, act: () => { set(undefined); } },
    ...WISHES.map(([w, label]): Item => ({ label, checked: now?.prefer === w, act: () => { set(w); } })),
  ]);
}

/** What anybody can think of a song, album or artist. */
export function markItems(e: MouseEvent, t: Target): Item[] {
  const hidden = marks.hidden(t);
  return [
    { label: "Rate…", icon: "discover", act: () => { chooseStars(e, t); } },
    ...(t.kind === "recording"
      ? [{ label: "Hate this song", checked: marks.hated(t), act: () => { marks.hate(t, !marks.hated(t)); } } satisfies Item]
      : []),
    { label: "Keep out of shuffle", checked: hidden, act: () => { marks.hide(t, !hidden); } },
    ...(t.kind === "recording"
      ? []
      : [{ label: "Which files play…", act: () => { notices.attempt(chooseCopies(e, t.kind === "artist" ? { level: "artist", artist: t.id } : { level: "album", album: t.id })); } } satisfies Item]),
    ...(curation.allowed ? [{ label: "Correct it…", icon: "settings", act: () => { router.go({ page: "edit", of: t }); } } satisfies Item] : []),
  ];
}

export const SHUFFLERS: readonly (readonly [Shuffler, string])[] = [
  ["spread", "Keep an artist's songs apart"],
  ["weighted", "Favourites more often"],
  ["pure", "Plain chance"],
];

/** How to shuffle, on a right click of the shuffle button. */
export function shuffleMenu(e: MouseEvent): void {
  menu.open(e, SHUFFLERS.map(([how, label]) => ({ label, checked: how === player.shuffler, act: () => { player.setShuffler(how); } })));
}

/** What can be done with an entry that waits in the queue. */
export function queueItems(e: QueueEntry): Item[] {
  const at = player.queued.findIndex((q) => q.id === e.id);
  const before = player.queued[at - 1];
  const after = player.queued[at + 1];
  return [
    ...(at < 0 ? [{ label: "Move into your queue", icon: "queue", act: () => { player.move(e.id); } } satisfies Item] : []),
    ...(at > 0 && before !== undefined ? [{ label: "Move up", icon: "up", act: () => { player.move(e.id, before.id); } } satisfies Item] : []),
    ...(at >= 0 && after !== undefined ? [{ label: "Move down", icon: "down", act: () => { player.move(e.id, player.queued[at + 2]?.id); } } satisfies Item] : []),
    { label: "Remove from the queue", icon: "close", act: () => { player.remove(e.id); } },
  ];
}

/** The menu of some songs; one song also leads to its album and artist. */
export function songMenu(e: MouseEvent, tracks: readonly Track[], more: Item[] = []): void {
  const ids = tracks.map((t) => t.id);
  const only = tracks.length === 1 ? tracks[0] : undefined;
  const artist = only?.artist_id;
  const own = ownable(tracks);
  menu.open(e, [
    { label: "Play next", icon: "queue", act: () => { player.playNext(ids); } },
    { label: "Add to queue", icon: "list", act: () => { player.enqueue(ids); } },
    { label: "Add to a playlist…", icon: "plus", act: () => { notices.attempt(choosePlaylist(e, tracks)); } },
    ...(own.length === 0 ? [] : [{ label: "Download into the library", icon: "down", act: () => { notices.attempt(download(own)); } } satisfies Item]),
    ...(only === undefined
      ? []
      : [...markItems(e, { kind: "recording", id: only.recording }),
        { label: "About this song", icon: "songs", act: () => { router.go({ page: "song", id: only.recording }); } } satisfies Item,
        { label: "Go to album", icon: "albums", act: () => { router.go({ page: "album", id: only.album_id }); } } satisfies Item]),
    ...(artist === null || artist === undefined
      ? []
      : [{ label: "Go to artist", icon: "artists", act: () => { router.go({ page: "artist", id: artist }); } } satisfies Item]),
    ...more,
  ]);
}
