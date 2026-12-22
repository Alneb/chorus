// What was heard, as raw events; the server counts the listens. Kept in this browser until the
// server has them, so a lost connection loses nothing (sending twice is harmless: `seq` is unique).
import { api, type Schemas } from "../api/client";

type Event = Schemas["PlayEventIn"];
type Kind = Schemas["PlayEventKind"];

const PREFIX = "chorus.play.";

function read(key: string): Event[] {
  try {
    // eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- written below, by this class
    const events: Event[] = JSON.parse(localStorage.getItem(key) ?? "[]");
    return events;
  } catch {
    return [];
  }
}

export class PlayLog {
  #play: { id: string; track: Schemas["TrackUid"]; seq: number } | undefined;
  #sending = false;
  /** Something was noted while a round was on its way: it goes in the next one, at once. */
  #more = false;

  begin(track: Schemas["TrackUid"], at: number): void {
    this.#play = { id: crypto.randomUUID(), track, seq: 0 };
    this.note({ kind: "started", at });
  }

  note(event: Kind): void {
    const play = this.#play;
    if (play === undefined) return;
    const key = PREFIX + play.id;
    const events = read(key);
    events.push({ play: play.id, track: play.track, seq: play.seq++, at: Date.now(), event });
    localStorage.setItem(key, JSON.stringify(events));
    if (event.kind === "ended") this.#play = undefined;
    void this.flush();
  }

  #owes(): boolean {
    return this.#more;
  }

  /** Send what is kept. A play the server refuses for good is dropped, with a warning. */
  async flush(): Promise<void> {
    if (this.#sending) {
      this.#more = true;
      return;
    }
    this.#sending = true;
    this.#more = false;
    let reached = false;
    try {
      const keys = Object.keys(localStorage).filter((k) => k.startsWith(PREFIX));
      for (const key of keys) {
        const events = read(key);
        if (events.length === 0) {
          localStorage.removeItem(key);
          continue;
        }
        const { response } = await api.POST("/api/plays", { body: { sent_at: Date.now(), events }, keepalive: true });
        if (!response.ok && (response.status >= 500 || response.status === 401)) return;
        if (!response.ok) console.warn("chorus refused a play:", response.status, events);
        // Events noted while this was on its way stay for the next round.
        const sent = new Set(events.map((e) => e.seq));
        const rest = read(key).filter((e) => !sent.has(e.seq));
        if (rest.length === 0) localStorage.removeItem(key);
        else localStorage.setItem(key, JSON.stringify(rest));
      }
      reached = true;
    } catch {
      // Offline: the next event or start tries again.
    } finally {
      this.#sending = false;
    }
    if (reached && this.#owes()) await this.flush();
  }
}
