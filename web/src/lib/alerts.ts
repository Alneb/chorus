// What the server wants a person to know: a service that refuses an account, broken streams.
import type { Schemas } from "./api/client";
import { provider } from "./format";

export type Alert = Schemas["AlertDto"];

const SERVICE: Record<Schemas["Sink"], string> = { listenbrainz: "ListenBrainz", lastfm: "Last.fm" };

const EXTRACTOR: Record<Schemas["ExtractorUpdateEvent"], string> = {
  broken: `Songs from ${provider("youtube")} can’t play right now. The server tries again by itself.`,
  canary_failed: "An update of what reads the streaming services failed its test: the old one stays.",
  rolled_back: "An update of what reads the streaming services was taken back.",
  held: "What reads the streaming services isn’t updated: an admin holds it.",
};

/** One of them in words, and the settings page where something can be done. */
export function told(a: Alert): { says: string; to?: "scrobbling" | "server" } {
  switch (a.kind) {
    case "sink_needs_credentials":
      return { says: `${SERVICE[a.protocol]} no longer accepts your account ${a.account_name}. Your listens wait here until you connect it again.`, to: "scrobbling" };
    case "loves_need_pro":
      return { says: `${SERVICE[a.protocol]} doesn’t take your hearts from here: that needs Last.fm Pro. Your listens are sent as always.`, to: "scrobbling" };
    case "api_account_refused":
      return { says: `${SERVICE[a.protocol]} refuses this server’s own key (${a.detail}). Nobody’s listens reach it until a new one is entered.`, to: "scrobbling" };
    case "extractor_update":
      return { says: EXTRACTOR[a.event], ...(a.event === "broken" ? {} : { to: "server" as const }) };
  }
}

/** The same alert keeps its name; when it comes back later it is a new one. */
export const nameOf = (a: Alert): string =>
  // `since` of the hearts is the last one refused: it moves, the alert is the same.
  a.kind === "loves_need_pro" ? `${a.kind} ${a.account}`
  : a.kind === "extractor_update" ? `${a.kind} ${a.event} ${String(a.at)}` : [a.kind, a.protocol, "account" in a ? a.account : "", String(a.since ?? "")].join(" ");
