// Music kept on this device, in the app only (docs/design/APP.md §6): the core's offline module
// over IPC (`offline_*` in apps/chorus). In the browser
// `offline.available` is false and nothing here is shown.
import { Channel, invoke } from "@tauri-apps/api/core";
import type { Schemas } from "./api/client";
import { inApp } from "./app";

export type PinKind = "album" | "artist" | "playlist" | "track" | "loved";
/** A pinned album is the album as a whole, whichever edition is open. */
export type PinRef =
  | { kind: "album"; id: Schemas["ReleaseGroupUid"] }
  | { kind: "artist"; id: Schemas["ArtistUid"] }
  | { kind: "playlist"; id: Schemas["PlaylistUid"] }
  | { kind: "track"; id: Schemas["TrackUid"] }
  | { kind: "loved"; id: "" };
export type Quality = Schemas["Quality"];
export interface OfflineSettings {
  quality: Quality;
  smart: boolean;
  smart_bytes: number;
}
/** What one pin keeps. */
export interface Kept {
  pin: PinRef;
  title: string;
  songs: number;
  /** How many of them are here already, and their size. */
  here: number;
  size: string;
}
interface View {
  line: string;
  pins: PinRef[];
  kept: Kept[];
  /** The size of what the pins keep, without limit; and of what no pin keeps, the cache. */
  chosen: string;
  loose: string;
  here: string[];
  size: string;
  /** The songs asked for that aren't here yet, out of all of them. */
  left: number;
  wanted: number;
  /** The songs that couldn't be downloaded, and why. */
  failed: { track: string; why: string }[];
  problem: string | null;
  settings: OfflineSettings;
  smart_label: string;
}

/** The smart cache's sizes, as the core offers them. */
export const BUDGETS = [1, 2, 5, 10, 20, 50].map((gb) => gb * 2 ** 30);

/** The songs of these that aren't known yet, asked of the device's own copy of the library. */
export async function offlineSongs(ids: readonly string[]): Promise<Schemas["TrackDto"][]> {
  return await invoke<Schemas["TrackDto"][]>("offline_songs", { ids });
}

class Offline {
  get available(): boolean {
    return inApp;
  }
  view: View | undefined = $state.raw();
  /** The songs that play without the server. */
  readonly #here = $derived(new Set(this.view?.here));
  /** The server has been out of reach for a while (ui/Offline.svelte): only what is here shows. */
  away = $state(false);
  #started = false;

  start(): void {
    if (!inApp || this.#started) return;
    this.#started = true;
    const views = new Channel<View>();
    views.onmessage = (v) => {
      this.view = v;
    };
    void invoke("offline_views", { channel: views });
  }

  /** Pressed, and not in the core's answer yet. */
  #pressed: Readonly<Record<string, boolean | undefined>> = $state.raw({});

  kept(kind: PinKind, id: string): boolean {
    return this.#pressed[`${kind}:${id}`] ?? this.view?.pins.some((p) => p.kind === kind && p.id === id) ?? false;
  }

  /** Whether this song plays without the server. */
  has(track: string): boolean {
    return this.#here.has(track);
  }

  async keep(kind: PinKind, id: string, on: boolean): Promise<void> {
    const key = `${kind}:${id}`;
    this.#pressed = { ...this.#pressed, [key]: on };
    try {
      await invoke("offline_pin", { pin: { kind, id }, on });
      // The core's own word follows; the press stands for it until then.
      await new Promise((done) => { setTimeout(done, 1_500); });
    } finally {
      this.#pressed = { ...this.#pressed, [key]: undefined };
    }
  }

  /** Try what failed again, now. */
  async retry(): Promise<void> {
    await invoke("offline_retry");
  }

  /** Delete the cache; what was chosen stays. */
  async emptyCache(): Promise<void> {
    await invoke("offline_empty_cache");
  }

  async set(settings: OfflineSettings): Promise<void> {
    await invoke("offline_settings", { settings });
  }
}

export const offline = new Offline();
