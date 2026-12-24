// Whose trouble it is, in words: this device has no network, chorus can't be reached, or something in front of it
// answers in its place. What chorus itself says (a streaming service that limits it, a missing song) is shown as it is.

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
  if (e instanceof Error && e.name === "Error" && e.message !== "") return e.message;
  return e instanceof SyntaxError ? "A login page answers instead of chorus. Reload the page to sign in." : unreached();
}

/** One streaming service's own trouble, as a sentence. */
export function serviceTrouble(name: string, message: string | null | undefined): string {
  const said = message ?? `${name} didn’t answer`;
  return `${said.charAt(0).toUpperCase()}${said.slice(1)}.`;
}
