// The app's own login at an Authelia in front of the server (apps/chorus/src/gate.rs): what its answers mean, in
// words. Pure: `npm test` covers it. The Kotlin app says the same (AutheliaLogin.kt).

/** What a step left to do. */
export type After = { kind: "open"; gate: string } | { kind: "more"; key: boolean; code: boolean; password: boolean; prefers_key: boolean };
export type More = Extract<After, { kind: "more" }>;

/** What the person at the key should do. */
export type AtKey = { kind: "looking" | "touch" | "touch_one" | "wrong_finger" } | { kind: "pin"; wrong: boolean; left: number | null };

export type Wrong =
  | { kind: "too_many"; seconds: number | null }
  | {
      kind:
        | "refused"
        | "unreachable"
        | "needs_page"
        | "cancelled"
        | "no_touch"
        | "other_key"
        | "replug"
        | "pin_blocked"
        | "no_pin"
        | "key_too_old"
        | "key_failed"
        | "elsewhere"
        | "unexpected";
    };

/** Which proof was given when something went wrong. */
export type Proof = "password" | "second password" | "code" | "key";

const REFUSED: Record<Proof, string> = {
  password: "Wrong name or password",
  "second password": "Wrong password",
  code: "Wrong code",
  key: "Key not accepted",
};

export function isWrong(e: unknown): e is Wrong {
  return typeof e === "object" && e !== null && "kind" in e && typeof e.kind === "string";
}

/** `undefined`: nothing to say, the person called it off. */
export function wrongWords(e: Wrong, proof: Proof, host: string): string | undefined {
  switch (e.kind) {
    case "refused":
      return REFUSED[proof];
    case "too_many":
      return `Too many tries. Wait ${e.seconds === null ? "a little" : `${String(Math.max(1, Math.ceil(e.seconds / 60)))} min`}.`;
    case "unreachable":
      return `${host} doesn’t answer.`;
    case "needs_page":
      return "Your password must be changed first, in your browser.";
    case "cancelled":
      return undefined;
    case "no_touch":
      return "No key was touched. Plug it in and try again.";
    case "other_key":
      return "This key isn’t registered for you.";
    case "replug":
      return "Too many wrong PINs. Take the key out, put it back and try again.";
    case "pin_blocked":
      return "This key’s PIN is blocked. Use a code.";
    case "no_pin":
      return "This key needs a PIN, and it has none yet.";
    case "key_too_old":
      return "This key is too old for this login.";
    case "key_failed":
      return "The key didn’t answer. Plug it in again.";
    case "elsewhere":
      return "This login isn’t for your server’s address.";
    case "unexpected":
      return `This app doesn’t understand ${host}.`;
  }
}

/** What the key waits for. */
export function keyWords(at: AtKey | undefined): string {
  switch (at?.kind) {
    case "touch":
      return "Touch your key";
    case "touch_one":
      return "Touch the key to use";
    case "wrong_finger":
      return "Finger not recognised. Try again";
    case "looking":
    case "pin":
    case undefined:
      return "Plug in your key";
  }
}

/** The word under the PIN's field; `undefined` before the first wrong one. */
export function pinWords(at: AtKey | undefined): string | undefined {
  if (at?.kind !== "pin" || !at.wrong) return undefined;
  if (at.left === null) return "Wrong PIN";
  return `Wrong PIN. ${String(at.left)} ${at.left === 1 ? "try" : "tries"} left`;
}
