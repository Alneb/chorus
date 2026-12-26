// This browser's choices: colours, light or dark, layout, volume. The server never sees them.
import { readStored } from "./stored";
export const THEMES = ["lamplight", "ember", "cherry", "rosewood", "iris", "dusk", "harbour", "reef", "pine", "moss", "fern", "citrus", "mono"] as const;
export const MODES = ["dark", "light", "system"] as const;
export const LAYOUTS = ["panes", "wide"] as const;
export const FRAMES = ["sheet", "lines"] as const;
export type Theme = (typeof THEMES)[number];
export type Mode = (typeof MODES)[number];
export type Layout = (typeof LAYOUTS)[number];
export type Frame = (typeof FRAMES)[number];
/** Which part of the library its lists show (ui/Where.svelte). */
export const WHERES = ["all", "server", "device"] as const;
export type Where = (typeof WHERES)[number];
export type Panel = "next" | "lyrics" | "about";

export const THEME_NAMES: Record<Theme, string> = {
  lamplight: "Lamplight", ember: "Ember", cherry: "Cherry", rosewood: "Rosewood", iris: "Iris", dusk: "Dusk", harbour: "Harbour",
  reef: "Reef", pine: "Pine", moss: "Moss", fern: "Fern", citrus: "Citrus", mono: "Mono",
};
export const MODE_NAMES: Record<Mode, string> = { dark: "Dark", light: "Light", system: "Like the system" };
export const LAYOUT_NAMES: Record<Layout, string> = { panes: "Three panes", wide: "Player on top" };
export const FRAME_NAMES: Record<Frame, string> = { sheet: "Sheet", lines: "Lines" };

const KEY = "chorus.prefs";

const stored = (): Partial<Record<string, unknown>> => readStored(KEY);

const one = <T extends string>(all: readonly T[], v: unknown, otherwise: T): T => all.find((x) => x === v) ?? otherwise;

class Prefs {
  theme: Theme = $state("lamplight");
  mode: Mode = $state("dark");
  layout: Layout = $state("panes");
  frame: Frame = $state("sheet");
  /** The player and an album's page take a little of the cover's colour (ui/tint.svelte.ts). */
  coverColour = $state(true);
  panel: Panel = $state("next");
  /** The panel is open: beside the page in the wide layout, and beside the cover in the whole-window player. */
  beside = $state(false);
  besideCover = $state(true);
  volume = $state(80);
  levelling = $state(true);
  /** Seconds a song runs into the next, and the equaliser's curve (player/effects.ts). */
  crossfade = $state(0);
  equaliser = $state("Off");
  /** How fast songs play, in percent. */
  speed = $state(100);
  /** Playlists in their folders. Usually they are one list (owner, 2026-12-24). */
  inFolders = $state(false);
  /** The side bar's "More" is open. */
  morePlaces = $state(false);
  /** Artist and search pages leave out what isn't in the library. */
  ownedOnly = $state(false);
  where: Where = $state("all");

  constructor() {
    const s = stored();
    // Ink became Mono.
    this.theme = s["theme"] === "ink" ? "mono" : one(THEMES, s["theme"], "lamplight");
    this.mode = one(MODES, s["mode"], "dark");
    this.layout = one(LAYOUTS, s["layout"], "panes");
    this.frame = one(FRAMES, s["frame"], "sheet");
    this.coverColour = s["coverColour"] !== false;
    this.panel = one(["next", "lyrics", "about"], s["panel"], "next");
    this.beside = s["beside"] === true;
    this.besideCover = s["besideCover"] !== false;
    this.volume = typeof s["volume"] === "number" ? Math.min(100, Math.max(0, s["volume"])) : 80;
    this.levelling = s["levelling"] !== false;
    this.crossfade = typeof s["crossfade"] === "number" ? Math.min(12, Math.max(0, s["crossfade"])) : 0;
    this.equaliser = typeof s["equaliser"] === "string" ? s["equaliser"] : "Off";
    this.speed = typeof s["speed"] === "number" ? Math.min(200, Math.max(50, s["speed"])) : 100;
    this.inFolders = s["inFolders"] === true;
    this.morePlaces = s["morePlaces"] === true;
    this.ownedOnly = s["ownedOnly"] === true;
    this.where = one(WHERES, s["where"], "all");
  }

  /** Call once inside a component: keeps <html> and the storage in step. */
  apply(): void {
    $effect(() => {
      const root = document.documentElement.dataset;
      root["themeName"] = this.theme;
      if (this.mode === "system") delete root["theme"];
      else root["theme"] = this.mode;
      const { theme, mode, layout, frame, coverColour, panel, beside, besideCover, volume, levelling, crossfade, equaliser, speed, inFolders, morePlaces, ownedOnly, where } = this;
      localStorage.setItem(KEY, JSON.stringify({ theme, mode, layout, frame, coverColour, panel, beside, besideCover, volume, levelling, crossfade, equaliser, speed, inFolders, morePlaces, ownedOnly, where }));
    });
  }
}

export const prefs = new Prefs();
