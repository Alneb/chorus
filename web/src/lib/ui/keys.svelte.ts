// The keys that work on every page, in one place: what the shell does with them, what the sheet of
// keys (“?”) and the command palette say about them.
import { marks } from "../marks.svelte";
import { player } from "../player";
import { prefs, type Panel } from "../prefs.svelte";
import { router } from "../router.svelte";
import { mute } from "./mute.svelte";

/** How far the arrow keys go in a song. */
const STEP_MS = 10_000;
export const LOUDER = 5;

class Sheet {
  open = $state(false);
}
/** The sheet that lists the keys. */
export const sheet = new Sheet();

/** What the frame around the page has room for; the shell keeps it. */
export const frame: { line: boolean; room: boolean } = { line: false, room: false };

/** The words or the queue: beside the page where there is room, else in the player. */
export function openPanel(to: Panel, { line, room } = frame): void {
  if (line && room) prefs.beside = !(prefs.beside && prefs.panel === to);
  else if (!room && router.route.page === "now") prefs.besideCover = !(prefs.besideCover && prefs.panel === to);
  else if (!room) {
    prefs.besideCover = true;
    router.go({ page: "now" });
  }
  prefs.panel = to;
}

function love(): void {
  if (player.track === undefined) return;
  const of = { kind: "recording", id: player.track.recording } as const;
  marks.love(of, !marks.loved(of));
}

function seek(by: number): void {
  if (player.track !== undefined) player.seek(Math.max(0, Math.min(player.duration, player.position + by)));
}
const louder = (by: number): void => { player.setVolume(Math.max(0, Math.min(100, player.volume + by))); };

interface Key {
  /** As `KeyboardEvent.key` says it, small. */
  on: readonly string[];
  shown: string;
  does: string;
  act: () => void;
}
const key = (on: readonly string[], shown: string, does: string, act: () => void): Key => ({ on, shown, does, act });

export const KEYS: readonly Key[] = [
  key([" "], "Space", "Play or pause", () => { player.toggle(); }),
  key(["n"], "N", "Next song", () => { player.next(); }),
  key(["p"], "P", "Previous song", () => { player.previous(); }),
  key(["arrowleft"], "←", "Back 10 seconds", () => { seek(-STEP_MS); }),
  key(["arrowright"], "→", "Forward 10 seconds", () => { seek(STEP_MS); }),
  key(["-"], "−", "Quieter", () => { louder(-LOUDER); }),
  key(["+", "="], "+", "Louder", () => { louder(LOUDER); }),
  key(["m"], "M", "Mute", () => { mute.toggle(); }),
  key(["l"], "L", "Love this song", love),
  key(["s"], "S", "Shuffle", () => { player.toggleShuffle(); }),
  key(["r"], "R", "Repeat", () => { player.cycleRepeat(); }),
  key(["q"], "Q", "Next songs", () => { openPanel("next"); }),
  key(["y"], "Y", "Lyrics", () => { openPanel("lyrics"); }),
  key(["?"], "?", "These keys", () => { sheet.open = true; }),
];

/** Keys that do their own work elsewhere, for the sheet alone. */
export const OTHERS: readonly (readonly [string, readonly (readonly [string, string])[]])[] = [
  ["Find", [["/", "Search"], ["Ctrl K", "Do something by its name"]]],
  ["In a list of songs", [["↑ ↓", "Move"], ["Enter", "Play"], ["Shift ↑ ↓", "Pick several"], ["Ctrl A", "Pick all"], ["Ctrl C, Ctrl V", "Copy to a playlist"], ["Delete", "Take out"], ["Esc", "Let go"]]],
  ["Anywhere", [["Ctrl Z", "Undo what was just done"]]],
  ["In the next songs", [["Alt ↑ ↓", "Move what is picked"]]],
];

/** The button last pressed with the mouse. It keeps the focus, but Space is the player's then, not the same press again. */
let hit: Element | undefined;
export function pointed(e: PointerEvent): void {
  hit = e.target instanceof Element ? (e.target.closest("button, a, summary") ?? undefined) : undefined;
  if (hit?.closest("[role=menu], [role=dialog]")) hit = undefined;
}

/** The key's own work, unless what has the focus needs that key itself. */
export function keyFor(e: KeyboardEvent, on: Element | undefined): Key | undefined {
  const pressed = e.key.toLowerCase();
  if (pressed === "tab") hit = undefined;
  if (pressed === " " && on !== undefined && on === hit) {
    // Out of its reach: some browsers press a button when the key comes up.
    if (on instanceof HTMLElement) on.blur();
    return KEYS.find((k) => k.on.includes(pressed));
  }
  const own = pressed === " " ? "button, a, input, summary, [role=menu]" : pressed.startsWith("arrow") ? "input, [role=menu], [role=slider], [role=tablist], [role=radiogroup]" : "[role=menu]";
  return on?.closest(own) ? undefined : KEYS.find((k) => k.on.includes(pressed));
}
