// Music kept on this device, in the app only (docs/design/APP.md §6): the core's offline module
// over IPC (`offline_*` in apps/chorus). In the browser `offline.available` is false and nothing
// here is shown.
import { Channel, invoke } from "@tauri-apps/api/core";
import type { Schemas } from "./api/client";
import { inApp } from "./app";

export type PinKind = "album" | "artist" | "playlist" | "track" | "loved";
export interface PinRef {
  kind: PinKind;
  id: string;
}
export type Quality = Schemas["Quality"];
export interface OfflineSettings {
  quality: Quality;
  smart: boolean;
  smart_bytes: number;
}
interface View {
  line: string;
  pins: PinRef[];
  here: string[];
  size: string;
  waiting: number;
  downloading: number;
  problem: string | null;
  settings: OfflineSettings;
  smart_label: string;
}

/** The smart cache's sizes, as the core offers them. */
export const BUDGETS = [1, 2, 5, 10, 20, 50].map((gb) => gb * 2 ** 30);

class Offline {
  readonly available = inApp;
  view: View | undefined = $state.raw();
  #started = false;

  start(): void {
    if (!this.available || this.#started) return;
    this.#started = true;
    const views = new Channel<View>();
    views.onmessage = (v) => {
      this.view = v;
    };
    void invoke("offline_views", { channel: views });
  }

  kept(kind: PinKind, id: string): boolean {
    return this.view?.pins.some((p) => p.kind === kind && p.id === id) ?? false;
  }

  async keep(kind: PinKind, id: string, on: boolean): Promise<void> {
    await invoke("offline_pin", { pin: { kind, id }, on });
  }

  async set(settings: OfflineSettings): Promise<void> {
    await invoke("offline_settings", { settings });
  }
}

export const offline = new Offline();
