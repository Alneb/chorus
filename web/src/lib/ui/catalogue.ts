// "Download all their albums": what only streams here, then each album that isn't here, one after the
// other, so that the streaming services are asked as gently as by a person who opens them.
import type { Schemas } from "../api/client";
import { fullArtist, messageOf, type Track } from "../data";
import { ask as ownNow, ownable } from "../downloads";
import { wanted } from "../discography";
import { count } from "../format";
import { fetchAlbum } from "../found";
import { notices } from "../notices.svelte";
import { ask } from "./ask.svelte";

/** Failures in a row after which the services are left alone. */
const ENOUGH = 3;
let going: { name: string; stopped: boolean } | undefined;

/** `streamed`: their songs in the library, those without a file are downloaded too. */
export async function downloadCatalogue(at: string, name: string, streamed: () => Promise<readonly Track[]>): Promise<void> {
  if (going !== undefined) {
    const run = going;
    notices.say(`Still asking for the albums of ${run.name}.`, { label: "Stop", act: () => { run.stopped = true; return Promise.resolve(); } });
    return;
  }
  if ((await fullArtist.last(at)) === undefined) notices.say("Asking for their albums…");
  const [all, here] = await Promise.all([fullArtist(at), streamed()]);
  const albums = wanted(all.albums);
  const songs = ownable(here);
  if (albums.length === 0 && songs.length === 0) {
    notices.say("There is nothing to download.");
    return;
  }
  const what = [...(songs.length > 0 ? [`${count(songs.length, "song")} of the library that only ${songs.length === 1 ? "streams" : "stream"}`] : []), ...(albums.length > 0 ? [`${count(albums.length, "album")} you don’t have, singles and EPs included`] : [])].join(", and ");
  const text = `The server downloads ${what}. ${albums.length > 0 ? "Live albums and compilations are left out. The albums are looked for one after the other: keep chorus open until it says that all are asked for." : ""}`.trim();
  if (!(await ask.sure({ title: `Download all albums by ${name}?`, text, action: "Download" }))) return;
  await run(name, songs, albums);
}

async function run(name: string, songs: readonly Track[], albums: readonly Schemas["AlbumCardDto"][]): Promise<void> {
  // Another was begun while this one asked.
  if (going !== undefined) return;
  const mine = { name, stopped: false };
  going = mine;
  const stop = { label: "Stop", act: () => { mine.stopped = true; return Promise.resolve(); } };
  let asked = 0;
  let without = 0;
  let row = 0;
  let why = "";
  try {
    if (songs.length > 0) asked += await ownNow(songs);
    for (const [i, a] of albums.entries()) {
      if (mine.stopped || row === ENOUGH) break;
      notices.say(`Album ${String(i + 1)} of ${String(albums.length)}: ${a.title}`, stop);
      try {
        const got = await fetchAlbum(a.at);
        asked += got.asked;
        if (got.nothing) without++;
        row = 0;
      } catch (e) {
        why = messageOf(e);
        without++;
        row++;
      }
    }
  } finally {
    going = undefined;
  }
  const end = mine.stopped ? "Stopped. " : row === ENOUGH ? `Stopped: the last albums couldn’t be asked for. ${why} ` : "";
  const left = without > 0 ? ` ${count(without, "album")} couldn’t be found now.` : "";
  notices.say(`${end}The server is downloading ${count(asked, "song")} by ${name}. See Downloads.${left}`);
}
