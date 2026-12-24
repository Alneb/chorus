// What can be done with an album or artist the library doesn't have: the same on its page and on its cards.
// An artist's songs here are the ones they are known for.
import { curation } from "../curation.svelte";
import { artistSongs, fullAlbum, type Track } from "../data";
import { downloading } from "../downloading.svelte";
import { downloadAlbum, gathered, playListed, type Listed } from "../found";
import { notices } from "../notices.svelte";
import { player } from "../player";
import type { Route } from "../router.svelte";
import { copyAddress } from "./actions";
import { adding } from "./adding.svelte";
import { downloadCatalogue } from "./catalogue";
import { menu } from "./menu.svelte";
import { standing } from "../standing.svelte";
import { follow, want } from "../wanted";

type Found = Extract<Route, { page: "found" }>;

async function songsOf({ what, at }: Found): Promise<readonly Listed[]> {
  const from = what === "album" ? fullAlbum : artistSongs;
  // A service may take a while to answer.
  if ((await from.last(at)) === undefined) notices.say(what === "album" ? "Asking for its songs…" : "Asking for their songs…");
  return what === "album" ? (await fullAlbum(at)).tracks : (await artistSongs(at)).songs;
}

export function playFound(of: Found, shuffled = player.shuffled): void {
  notices.attempt(songsOf(of).then((songs) => playListed(songs, { shuffled })));
}

/** `songs`: as the page lists them, which has buttons to play them. */
export function foundMenu(e: MouseEvent, of: Found, name: string, songs?: readonly Listed[]): void {
  const gather = (then: (tracks: Track[]) => void) => (): void => {
    notices.attempt((async () => {
      const tracks = await gathered(songs ?? (await songsOf(of)));
      if (tracks.length > 0) then(tracks);
    })());
  };
  menu.open(e, [
    { label: "Play next", icon: "queue", quick: true, act: gather((t) => { player.playNext(t.map((x) => x.id)); }) },
    { label: "Add to queue", icon: "list", quick: true, act: gather((t) => { player.enqueue(t.map((x) => x.id)); }) },
    { label: "Add to a playlist…", icon: "plus", quick: true, act: gather((t) => { adding.tracks = t; }) },
    ...(songs === undefined ? [
      { label: "Play", icon: "play", act: () => { playFound(of); } } as const,
      { label: "Shuffle", icon: "shuffle", act: () => { playFound(of, true); } } as const,
    ] : []),
    ...(curation.allowed && !downloading.readOnly ? [
      of.what === "album"
        ? { label: "Download to the server", icon: "get", act: () => { notices.attempt(downloadAlbum(of.at), "Asking the server to download…"); } } as const
        : { label: "Download all their albums…", icon: "get", act: () => { notices.attempt(downloadCatalogue(of.at, name, () => Promise.resolve([]))); } } as const,
    ] : []),
    ...(standing.guest ? [] : [
      of.what === "album"
        ? { label: "Add to Wanted", icon: "wanted", act: () => { notices.attempt(want(of.at), "Looking at its songs…"); } } as const
        : { label: "Want their new albums", icon: "wanted", act: () => { notices.attempt(follow(of.at, name)); } } as const,
    ]),
    { label: "Copy link", icon: "link", act: () => { notices.attempt(copyAddress(of)); } },
  ], name);
}
