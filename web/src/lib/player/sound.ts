// How this device sounds, in the apps: the client core offers and keeps it (sound_choice.rs).
import { invoke } from "@tauri-apps/api/core";

export interface Choices {
  names: string[];
  /** The place of the chosen one. */
  now: number;
}

export interface SoundMenu {
  level: Choices;
  crossfade: Choices;
  equaliser: Choices;
  speed: Choices;
}

export const readSound = (): Promise<SoundMenu> => invoke("sound");
export const changeSound = (kind: keyof SoundMenu, which: number): Promise<SoundMenu> => invoke("change_sound", { to: { kind, which } });
