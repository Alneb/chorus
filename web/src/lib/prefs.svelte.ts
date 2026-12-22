// This browser's choices: colours, light or dark, layout, volume. The server never sees them.
import { readStored } from "./stored";
export const THEMES = ["lamplight", "rosewood", "moss", "citrus", "ink"] as const;
export const MODES = ["dark", "light", "system"] as const;
export const LAYOUTS = ["panes", "wide"] as const;
export type Theme = (typeof THEMES)[number];
export type Mode = (typeof MODES)[number];
export type Layout = (typeof LAYOUTS)[number];
export type Panel = "next" | "lyrics" | "about";

export const THEME_NAMES: Record<Theme, string> = { lamplight: "Lamplight", rosewood: "Rosewood", moss: "Moss", citrus: "Citrus", ink: "Ink" };
export const MODE_NAMES: Record<Mode, string> = { dark: "Dark", light: "Light", system: "Like the system" };
export const LAYOUT_NAMES: Record<Layout, string> = { panes: "Three panes", wide: "Wide, player on top" };

const KEY = "chorus.prefs";

const stored = (): Partial<Record<string, unknown>> => readStored(KEY);

const one = <T extends string>(all: readonly T[], v: unknown, otherwise: T): T => all.find((x) => x === v) ?? otherwise;

class Prefs {
  theme: Theme = $state("lamplight");
  mode: Mode = $state("dark");
  layout: Layout = $state("panes");
  panel: Panel = $state("next");
  volume = $state(80);
  levelling = $state(true);
  /** Seconds a song runs into the next, and the equaliser's curve (player/effects.ts). */
  crossfade = $state(0);
  equaliser = $state("Off");
  /** The sidebar's playlists: in their folders, or one list. */
  playlistFolders = $state(true);
  /** Artist and search pages leave out what isn't in the library. */
  ownedOnly = $state(false);

  constructor() {
    const s = stored();
    this.theme = one(THEMES, s["theme"], "lamplight");
    this.mode = one(MODES, s["mode"], "dark");
    this.layout = one(LAYOUTS, s["layout"], "panes");
    this.panel = one(["next", "lyrics", "about"], s["panel"], "next");
    this.volume = typeof s["volume"] === "number" ? Math.min(100, Math.max(0, s["volume"])) : 80;
    this.levelling = s["levelling"] !== false;
    this.crossfade = typeof s["crossfade"] === "number" ? Math.min(12, Math.max(0, s["crossfade"])) : 0;
    this.equaliser = typeof s["equaliser"] === "string" ? s["equaliser"] : "Off";
    this.playlistFolders = s["playlistFolders"] !== false;
    this.ownedOnly = s["ownedOnly"] === true;
  }

  /** Call once inside a component: keeps <html> and the storage in step. */
  apply(): void {
    $effect(() => {
      const root = document.documentElement.dataset;
      root["themeName"] = this.theme;
      if (this.mode === "system") delete root["theme"];
      else root["theme"] = this.mode;
      const { theme, mode, layout, panel, volume, levelling, crossfade, equaliser, playlistFolders, ownedOnly } = this;
      localStorage.setItem(KEY, JSON.stringify({ theme, mode, layout, panel, volume, levelling, crossfade, equaliser, playlistFolders, ownedOnly }));
    });
  }
}

export const prefs = new Prefs();
