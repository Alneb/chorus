// Whether this browser is the player, by its own lights (CONNECT.md §What a client keeps). Pure. The
// apps keep the same rules (crates/chorus-client-core/src/connect/seat.rs), and both answer
// crates/chorus-client-core/tests/connect-examples.json alike: change a rule there first.

/** This client's part in the session. */
export type Seat =
  /** Another device is the player, or none is. */
  | "remote"
  /** The user pressed play here, and the server hasn't confirmed it yet. */
  | "claiming"
  /** The player, in this turn. */
  | { player: number };

/** Whose the session is, as the server says. `arriving`: our `start` came, the old player still plays. */
export type Whose = { mine: number } | "arriving" | "others" | "nobodys";

export type SeatEvent =
  /** Sound began here, and not because the server said so (`played_offline`: it couldn't be told). */
  | "played"
  | "played_offline"
  | { start: number }
  | { stop: number }
  /** The session as the server sees it now, and whether sound comes from here. */
  | { session: { whose: Whose; sounding: boolean } }
  /** The connection is back. */
  | { back: { sounding: boolean } };

export type Act =
  /** Tell the server the user plays here. */
  | "claim"
  /** Answer the `start`, then carry it out. */
  | { begin: number }
  /** Stop the sound. */
  | "silence"
  /** Tell the server what plays here, in our turn. */
  | "report";

export interface SharedView {
  active?: number | null;
  moving_to?: number | null;
  epoch?: number;
}

export function whose(view: SharedView, me: number | undefined): Whose {
  if (me === undefined) return "nobodys";
  if (view.active === me) return { mine: view.epoch ?? 0 };
  if (view.moving_to === me) return "arriving";
  return view.active === null || view.active === undefined ? "nobodys" : "others";
}

export function next(seat: Seat, event: SeatEvent): [Seat, Act | null] {
  if (event === "played") return seat === "remote" ? ["claiming", "claim"] : [seat, null];
  if (event === "played_offline") return ["claiming", null];
  if ("start" in event) {
    // Sent before the server heard our claim: playing here is newer.
    return seat === "claiming" ? [seat, null] : [{ player: event.start }, { begin: event.start }];
  }
  if ("stop" in event) {
    const old = seat === "claiming" || (typeof seat === "object" && event.stop < seat.player);
    return old ? [seat, null] : ["remote", "silence"];
  }
  if ("session" in event) {
    const { whose: of, sounding } = event.session;
    if (typeof of === "object") return [{ player: of.mine }, null];
    if (of === "arriving" || typeof seat !== "object") return [seat, null];
    // Away while playback moved, or the server restarted. Still sounding, we say so: the server
    // makes us the player again, or tells us to stop.
    return sounding ? [seat, "report"] : ["remote", null];
  }
  if (seat === "claiming") return event.back.sounding ? [seat, "claim"] : ["remote", null];
  return [seat, typeof seat === "object" && event.back.sounding ? "report" : null];
}
