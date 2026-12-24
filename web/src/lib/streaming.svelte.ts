// The user's streams that are loading or just failed, as the server pushes them over the event
// socket: the player's waiting words.
import { api, type Schemas } from "./api/client";
import { messageOf, must } from "./data";

type Activity = Schemas["StreamActivityDto"];
type TrackId = Schemas["TrackUid"];

class Streaming {
  #items: readonly Activity[] = $state.raw([]);

  /** What the server says now: all of them each time. */
  heard(items: readonly Activity[]): void {
    this.#items = items;
  }

  of(track: TrackId | undefined): Activity | undefined {
    return this.#items.find((a) => a.track === track);
  }
}

export const streaming = new Streaming();

/** Why `track` failed: what the server says of its last try, or that the server itself is the trouble (asked once, after the audio element's error). */
export async function failureReason(track: TrackId): Promise<string | undefined> {
  try {
    const { items } = must(await api.GET("/api/streams"));
    return items.find((a) => a.track === track && a.phase === "failed")?.reason ?? undefined;
  } catch (e) {
    return messageOf(e).replace(/\.$/, "");
  }
}
