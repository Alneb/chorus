// A picture that didn't come: is there none, or did it fail? The server's "there is none" is kept by the
// browser for an hour, so asking what it said costs nothing. A new song gets its picture some seconds
// after it: asked twice more, past that kept answer, and once for however many covers show it.

type Fetch = (url: string, how: { cache: RequestCache }) => Promise<{ status: number; ok: boolean }>;

const AGAIN = [5000, 30_000];
const chased = new Map<string, { chase: Promise<boolean>; at: number }>();

/** Whether the server has no such picture. `false` when nobody can say: the server is away. */
export async function isNone(url: string, ask: Fetch = fetch): Promise<boolean> {
  try {
    return (await ask(url, { cache: "force-cache" })).status === 404;
  } catch {
    return false;
  }
}

/** So long a "there is none" is believed: a page left open for days asks again when the cover is shown again. */
const BELIEVED = 10 * 60_000;

/** Whether it came after all; asked for once by however many covers show it, and not again for a while. */
export function comesLater(url: string, ask: Fetch = fetch, waits: readonly number[] = AGAIN, believed = BELIEVED): Promise<boolean> {
  const under = chased.get(url);
  if (under !== undefined && Date.now() - under.at < believed) return under.chase;
  const chase = (async (): Promise<boolean> => {
    for (const wait of waits) {
      await new Promise((done) => setTimeout(done, wait));
      if (await ask(url, { cache: "reload" }).then((r) => r.ok, () => false)) return true;
    }
    return false;
  })();
  chased.set(url, { chase, at: Date.now() });
  return chase;
}
