// The command palette (Ctrl+K): everything the player and the pages can do, by name.
import { curation } from "../curation.svelte";
import { player } from "../player";
import { FRAME_NAMES, FRAMES, LAYOUT_NAMES, LAYOUTS, MODE_NAMES, MODES, prefs, THEME_NAMES, THEMES } from "../prefs.svelte";
import { forGuest } from "../guest";
import { router, type Route } from "../router.svelte";
import { standing } from "../standing.svelte";
import type { IconName } from "./icons";
import { openPanel, sheet } from "./keys.svelte";
import { mute } from "./mute.svelte";

export interface Command {
  /** The page it opens. */
  to?: Route;
  label: string;
  icon: IconName;
  /** The key that does the same without the palette. */
  key?: string;
  act: () => void;
}

const place = (label: string, icon: IconName, to: Route): Command => ({
  label,
  icon,
  to,
  act: () => {
    router.go(to);
  },
});

const PLACES: readonly Command[] = [
  place("Home", "home", { page: "home" }),
  place("Search", "search", { page: "search" }),
  place("Albums", "albums", { page: "albums" }),
  place("Artists", "artists", { page: "artists" }),
  place("Songs", "songs", { page: "songs" }),
  place("Loved songs", "heart", { page: "loved" }),
  place("Playlists", "list", { page: "playlists" }),
  place("Genres", "genres", { page: "genres" }),
  place("Composers", "composers", { page: "composers" }),
  place("History", "history", { page: "history" }),
  place("Statistics", "history", { page: "stats" }),
  place("Loved and rated", "heart", { page: "marks" }),
  place("Now playing", "play", { page: "now" }),
  place("Downloads", "down", { page: "downloads" }),
  place("Tidy up", "tidy", { page: "tidy" }),
  place("Settings", "settings", { page: "settings" }),
  place("Apps & passwords", "settings", { page: "settings", tab: "apps" }),
  place("Account", "settings", { page: "settings", tab: "account" }),
];

/** The commands as they read now ("Pause" while something plays). */
export function commands(): Command[] {
  const repeat = { off: "Repeat everything", all: "Repeat this song", one: "Stop repeating" }[player.repeat];
  return [
    { label: player.playing ? "Pause" : "Play", icon: player.playing ? "pause" : "play", key: "Space", act: player.toggle },
    { label: "Next song", icon: "next", key: "N", act: player.next },
    { label: "Previous song", icon: "previous", key: "P", act: player.previous },
    { label: player.shuffled ? "Stop shuffling" : "Shuffle", icon: "shuffle", key: "S", act: player.toggleShuffle },
    { label: repeat, icon: "repeat", key: "R", act: player.cycleRepeat },
    { label: mute.on ? "Sound on" : "Mute", icon: mute.on ? "volume" : "mute", key: "M", act: () => { mute.toggle(); } },
    { label: "Next songs", icon: "queue", key: "Q", act: () => { openPanel("next"); } },
    { label: "Lyrics", icon: "lyrics", key: "Y", act: () => { openPanel("lyrics"); } },
    { label: "All keys", icon: "key", key: "?", act: () => { sheet.open = true; } },
    ...player.devices
      .filter((d) => !d.chosen)
      .map((d): Command => ({ label: `Play on ${d.name}`, icon: "device", act: () => { player.transfer(d.id); } })),
    ...PLACES.filter((p) => curation.allowed || (p.to?.page !== "downloads" && p.to?.page !== "tidy")).filter((p) => !standing.guest || (p.to !== undefined && forGuest(p.to, false) === p.to)),
    ...THEMES.map((t): Command => ({ label: `Colours: ${THEME_NAMES[t]}`, icon: "settings", act: () => { prefs.theme = t; } })),
    ...MODES.map((m): Command => ({ label: `Light or dark: ${MODE_NAMES[m]}`, icon: "settings", act: () => { prefs.mode = m; } })),
    ...FRAMES.map((f): Command => ({ label: `Style: ${FRAME_NAMES[f]}`, icon: "settings", act: () => { prefs.frame = f; } })),
    ...LAYOUTS.map((l): Command => ({ label: `Layout: ${LAYOUT_NAMES[l]}`, icon: "settings", act: () => { prefs.layout = l; } })),
  ];
}

const plain = (s: string): string => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** Those whose name has every typed word at the start of one of its own. */
export function matching(all: readonly Command[], typed: string): Command[] {
  const asked = plain(typed).split(/\s+/).filter((w) => w !== "");
  return all.filter((c) => {
    const words = plain(c.label).split(/[\s:]+/);
    return asked.every((a) => words.some((w) => w.startsWith(a)));
  });
}

class Palette {
  open = $state(false);
}

export const palette = new Palette();
