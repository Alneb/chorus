// The person's own music in a folder of this computer, in the app only (docs/design/DEVICE-FILES.md): the core's
// `own_files` over IPC (`own_files_*` in apps/chorus).
import { invoke } from "@tauri-apps/api/core";
import { inApp } from "./app";
import { showing } from "./coreViews";

interface View {
  folder: string | null;
  files: number;
  /** How many of them are songs of the library, which play from here. */
  known: number;
  /** Those that aren't, and play from here alone. */
  others: number;
  /** Files with no artist in their tags or their name. */
  nameless: number;
  reading: boolean;
  problem: string | null;
  /** Where downloads lie as plain files; none: only inside the app. */
  downloads: string | null;
}

class OwnFiles {
  view: View | undefined = $state.raw();
  #started = false;

  start(): void {
    if (!inApp || this.#started) return;
    this.#started = true;
    // An app older than this page doesn't know it: nothing of it shows, and it is asked again the next time.
    invoke("own_files_views", { channel: showing<View>((v) => { this.view = v; }) }).catch(() => { this.#started = false; });
  }

  /** Opens the system's window; nothing changes when it is closed. */
  async pick(): Promise<void> {
    await invoke("own_files_pick");
  }

  async forget(): Promise<void> {
    await invoke("own_files_forget");
  }

  async look(): Promise<void> {
    await invoke("own_files_look");
  }

  async openDownloads(): Promise<void> {
    await invoke("open_downloads");
  }
}

export const ownFiles = new OwnFiles();
