// The sleep timer of this device: what another one plays goes on.
import { player } from "../player";
import { RESTS, due, left, timer, type Playing, type Rest, type Timer } from "../player/sleep";
import { menu, type Item } from "./menu.svelte";

const LOOK = 250;

let set: Timer | undefined;
let looking: ReturnType<typeof setInterval> | undefined;

function playing(): Playing {
  const song = player.track?.id;
  return { song, left: player.duration > 0 ? player.duration - player.position : undefined };
}

function choose(rest: Rest | undefined): void {
  clearInterval(looking);
  set = rest === undefined ? undefined : timer(rest, performance.now(), playing());
  player.stopsAfterSong = set?.rest === "song";
  if (set !== undefined) looking = setInterval(look, LOOK);
}

function look(): void {
  // A song still loading can't be paused for sure: looked at again once it sounds.
  if (set === undefined || player.waiting || !due(set, performance.now(), playing())) return;
  choose(undefined);
  if (player.playing && !player.elsewhere) player.toggle();
}

/** The song menu's way to it, saying how long is left. */
export function sleepItem(e: MouseEvent): Item {
  const now = set === undefined ? "" : `: ${left(set, performance.now())}`;
  return {
    label: `Sleep timer${now}`,
    icon: "history",
    split: true,
    act: () => {
      menu.open(e, [
        { label: "Off", checked: set === undefined, act: () => { choose(undefined); } },
        ...RESTS.map((r): Item => ({ label: r === "song" ? "When this song ends" : `In ${r.toString()} minutes`, checked: set?.rest === r, act: () => { choose(r); } })),
      ], "Sleep timer");
    },
  };
}
