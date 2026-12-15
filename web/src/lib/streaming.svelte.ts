// The server's live stream board, polled while a streamed song loads (GET /api/streams).
import { api, type Schemas } from "./api/client";
import { must } from "./data";

type Activity = Schemas["StreamActivityDto"];
type TrackId = Schemas["TrackUid"];

class StreamState {
  /** The current track's entry on the server's board, while it is loading or after a failure. */
  activity = $state.raw<Activity | undefined>();
  #track: TrackId | undefined;

  /** The player's track changed: forget the last one's board entry. */
  follow(track: TrackId | undefined): void {
    if (track === this.#track) return;
    this.#track = track;
    this.activity = undefined;
  }

  async look(track: TrackId): Promise<void> {
    try {
      const { items } = must(await api.GET("/api/streams"));
      if (track === this.#track) this.activity = items.find((a) => a.track === track);
    } catch {
      // The player's own words cover an unreachable server.
    }
  }

  /** The song is playing now: a successful entry is no longer news. */
  clear(track: TrackId | undefined): void {
    if (track === this.#track && this.activity?.phase !== "failed") this.activity = undefined;
  }
}

export const streaming = new StreamState();

/** Why the server's last try of `track` failed, when it said (after the audio element's error). */
export async function failureReason(track: TrackId): Promise<string | undefined> {
  try {
    const { items } = must(await api.GET("/api/streams"));
    return items.find((a) => a.track === track && a.phase === "failed")?.reason ?? undefined;
  } catch {
    return undefined;
  }
}
