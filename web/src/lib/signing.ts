// The ways an app has into a server, and in what order it shows them. Pure: `npm test` covers it.
// The Kotlin app keeps the same order and words (SignIn.kt).
import type { IconName } from "./ui/icons";

/** What the server offers, as the core tells it (`login::Offers`). */
export interface Offers {
  password: boolean;
  pairing: boolean;
  /** The identity provider's host. */
  idp: string | null;
}

export interface WayIn {
  kind: "browser" | "password" | "code" | "key";
  /** What the core runs for the two that wait for somebody's yes. */
  by: "here" | "idp" | "pair";
  icon: IconName;
  label: string;
  note: string;
}

export const ADMIN = "For administrators. It can be taken back on the web.";

export function waysIn(offers: Offers): WayIn[] {
  const browser: WayIn = {
    kind: "browser",
    by: offers.idp === null ? "pair" : "idp",
    icon: "globe",
    label: "Sign in with the browser",
    note: offers.idp === null ? "On the server's own page" : `At ${offers.idp}, as usual`,
  };
  const password: WayIn = { kind: "password", by: "pair", icon: "person", label: "Name and password", note: "Of your account on this server" };
  const code: WayIn = { kind: "code", by: "pair", icon: "device", label: "With a code", note: "Approve it on a device already signed in" };
  const key: WayIn = { kind: "key", by: "pair", icon: "key", label: "Device key", note: "One made on the web for this device" };
  return [
    ...(offers.password ? [password] : []),
    ...(offers.pairing || offers.idp !== null ? [browser] : []),
    ...(offers.pairing ? [code] : []),
    key,
  ];
}

/** Past the login page in front of the server: that sign-in is enough, where chorus keeps no passwords of its own. The
    core asks in the browser if it isn't. */
export function wayAfterGate(offers: Offers): WayIn | undefined {
  const browser = waysIn(offers).find((w) => w.kind === "browser");
  return offers.password || !offers.pairing || browser === undefined ? undefined : { ...browser, by: "here" };
}

export interface Header {
  name: string;
  value: string;
}

/** The headers as the core reads them, one to a line; `null` when none is filled in. */
export function headerLines(headers: readonly Header[]): string | null {
  const lines = headers.map((h) => {
    const name = h.name.trim();
    const value = h.value.trim();
    // The whole line pasted into one field is as good.
    if (name === "") return value;
    return value === "" ? name : `${name.replace(/:$/, "")}: ${value}`;
  });
  const filled = lines.filter((l) => l !== "");
  return filled.length === 0 ? null : filled.join("\n");
}
