// A page left open over an upgrade of the server goes on with the old one's code. The name of the page's script
// changes with its content, so the start page tells.

const SCRIPT = /<script\b[^>]*\bsrc="([^"]+)"/g;

/** Whether the start page `html` runs other code than the scripts loaded here. */
export function isOther(html: string, loaded: readonly string[]): boolean {
  const named = Array.from(html.matchAll(SCRIPT), (m) => m[1]);
  return named.length > 0 && loaded.length > 0 && !named.some((src) => src !== undefined && loaded.includes(src));
}

/** Somebody is writing here. */
function writing(): boolean {
  const at = document.activeElement;
  return (at instanceof HTMLInputElement || at instanceof HTMLTextAreaElement) && at.value !== "";
}

let waiting = false;

/** After the connection was lost: a restarted server may be a newer one. The page is loaded again when nobody
    looks at it and `busy` is over. */
export async function look(busy: () => boolean): Promise<void> {
  if (waiting) return;
  const answer = await fetch("/", { cache: "no-store" });
  if (!answer.ok) return;
  const loaded = Array.from(document.querySelectorAll("script[src]"), (s) => s.getAttribute("src") ?? "");
  if (!isOther(await answer.text(), loaded)) return;
  waiting = true;
  const reload = (): void => {
    if (document.visibilityState === "hidden" && !busy() && !writing()) window.location.reload();
  };
  document.addEventListener("visibilitychange", reload);
  reload();
}
