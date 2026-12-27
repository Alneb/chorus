// Whose trouble it is, in words: this device has no network, chorus can't be reached, or something in front of it
// answers in its place. What chorus itself says (a streaming service that limits it, a missing song) is shown as it is.

import { isMistake } from "./steps.ts";

/** No answer at all came. */
export function unreached(online = navigator.onLine): string {
  return online ? "chorus can't be reached." : "This device has no network.";
}

/** An answer without words of chorus's own: a proxy's, a login page's, or a bare number. */
export function answered({ status, headers }: Pick<Response, "status" | "headers">): string {
  if (status === 429) {
    const wait = Number(headers.get("retry-after") ?? "");
    return `Too many requests from here at once. Try again in ${wait > 0 ? `${String(wait)} s` : "a moment"}.`;
  }
  if (status >= 502 && status <= 504) return "chorus can't be reached: only the proxy in front of it answers.";
  if (headers.get("content-type")?.toLowerCase().startsWith("text/html") === true) return "A login page answers instead of chorus. Reload the page to sign in.";
  return `chorus answered ${String(status)}.`;
}

/** Something that threw. A plain `Error` is chorus's own and says why; of a request, a page where data belongs is a
 *  login page's, and anything else is no answer. */
export function broken(e: unknown): string {
  if (isMistake(e)) return "Something went wrong in chorus.";
  if (e instanceof Error && e.name === "Error" && e.message !== "") return e.message;
  return e instanceof SyntaxError ? "A login page answers instead of chorus. Reload the page to sign in." : unreached();
}

/** Why nobody could say whether a song is to be had: the server's words, where it has any. */
export function unanswered(why: string | null | undefined): string {
  return why === null || why === undefined ? "The streaming services didn’t answer in time. Try again later." : serviceTrouble("", why);
}

/** What is said of a list `left` songs of which can't be had; `why`: somebody didn't answer, else nobody has them. */
export function lost(left: number, all: number, why: string | undefined): string {
  if (left === all) return why ?? "None of its songs could be found.";
  return `${left === 1 ? "1 song" : `${left.toLocaleString()} songs`} of it couldn’t be found${why === undefined ? "." : `: ${why}`}`;
}

/** One streaming service's own trouble, as a sentence. */
export function serviceTrouble(name: string, message: string | null | undefined): string {
  const said = message ?? `${name} didn’t answer`;
  return `${said.charAt(0).toUpperCase()}${said.slice(1)}.`;
}
