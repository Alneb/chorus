// The user's apps of other APIs that play now (Finamp over the Jellyfin API, a Subsonic app), as the event
// socket tells of them (CONNECT.md §Apps of other APIs). They play their own queue, so they are nowhere to
// send the music to: shown with their song, and with buttons where the app takes them.
import { api, type Schemas } from "./api/client";
import { must } from "./data";

export type AppPlaying = Schemas["AppPlaying"];

class Apps {
  list: readonly AppPlaying[] = $state.raw([]);
  /** Their window is open. */
  open = $state(false);
  /** When the list came, by this page's own clock. */
  #since = 0;
  #now = $state(0);

  heard(list: readonly AppPlaying[]): void {
    this.list = list;
    this.#since = this.#now = performance.now();
    if (list.length === 0) this.open = false;
  }

  /** While somebody looks: positions move by themselves between two reports. Answers how to stop. */
  watch(): () => void {
    const timer = setInterval(() => { this.#now = performance.now(); }, 500);
    return () => { clearInterval(timer); };
  }

  /** Where the app is in its song, when it says. */
  position(a: AppPlaying): number | undefined {
    if (a.position_ms === null || a.position_ms === undefined) return undefined;
    const moved = a.playing ? ((this.#now - this.#since) * (a.speed ?? 100)) / 100 : 0;
    return Math.min(a.position_ms + Math.max(0, moved), a.song?.duration_ms ?? Number.POSITIVE_INFINITY);
  }

  /** Press one of its buttons. It says itself what came of it. */
  async steer(a: AppPlaying, order: Schemas["Remote"]): Promise<void> {
    must(await api.POST("/api/apps/{device}/command", { params: { path: { device: a.device } }, body: order }));
  }
}

export const apps = new Apps();
