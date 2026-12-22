// Reads asked for at the same moment go to the server as one request (API.md, `POST /api/batch`):
// a page opens with a dozen, and the gate in front of a server counts requests.
import type { components } from "./schema";

type Send = (request: Request) => Promise<Response>;
interface Waiting {
  request: Request;
  path: string;
  done: (answer: Response) => void;
  failed: (why: unknown) => void;
}

/** The server's most. */
const MOST = 64;
/** How long the first read waits for others. */
const GATHER_MS = 4;
/** Reads that wait for another service, or are large: by themselves, so nothing waits for them where
    the answers arrive together (the app). */
const ALONE = /^\/api\/(discover|metadata|admin|sync|snapshot)\b|\/(versions|info|related|lyrics|waveform|sources|shuffled|track-ids|archive)\b/;

const LINE = /^\{"i":(\d+),"status":(\d+),"body":/;

/** One line of the answer: which path, and what it would have answered alone. */
export function answerOf(line: string): { i: number; answer: Response } | undefined {
  const head = LINE.exec(line);
  if (head === null || !line.endsWith("}")) return undefined;
  const status = Number(head[2]);
  const body = line.slice(head[0].length, -1);
  const empty = status === 204 || status === 205 || status === 304;
  return { i: Number(head[1]), answer: new Response(empty || body === "null" ? null : body, { status, headers: { "content-type": "application/json" } }) };
}

async function* linesOf(answer: Response): AsyncGenerator<string> {
  if (answer.body === null) return;
  const reader = answer.body.getReader();
  const text = new TextDecoder();
  let rest = "";
  for (;;) {
    const { done, value } = await reader.read();
    rest += done ? text.decode() : text.decode(value, { stream: true });
    const lines = rest.split("\n");
    rest = lines.pop() ?? "";
    yield* lines.filter((l) => l !== "");
    if (done) break;
  }
  if (rest !== "") yield rest;
}

export function batched(send: Send, gather = GATHER_MS): Send {
  let waiting: Waiting[] = [];
  /** A server from before batches answers 404 or 405: not asked again. */
  let known = true;

  const alone = (w: Waiting): void => {
    send(w.request).then(w.done, w.failed);
  };

  async function together(all: readonly Waiting[], first: Waiting): Promise<void> {
    const ask: components["schemas"]["Batch"] = { get: all.map((w) => w.path) };
    const left = new Map(all.entries());
    try {
      const answer = await send(
        new Request(new URL("/api/batch", first.request.url), { method: "POST", credentials: "same-origin", headers: { "content-type": "application/json" }, body: JSON.stringify(ask) }),
      );
      if (answer.status === 404 || answer.status === 405) known = false;
      if (!answer.ok) {
        // Signed out, or a gate's own answer: each read finds out by itself what it means for it.
        for (const w of all) alone(w);
        return;
      }
      for await (const line of linesOf(answer)) {
        const got = answerOf(line);
        const w = got === undefined ? undefined : left.get(got.i);
        if (got === undefined || w === undefined) continue;
        left.delete(got.i);
        w.done(got.answer);
      }
      // Cut short: the rest are asked for again.
      for (const w of left.values()) alone(w);
    } catch (why) {
      for (const w of left.values()) w.failed(why);
    }
  }

  function flush(): void {
    const now = waiting;
    waiting = [];
    for (let i = 0; i < now.length; i += MOST) {
      const some = now.slice(i, i + MOST);
      const [first] = some;
      if (first === undefined) continue;
      if (some.length === 1) alone(first);
      else void together(some, first);
    }
  }

  return (request) => {
    const url = new URL(request.url);
    if (request.method !== "GET" || !known || ALONE.test(url.pathname)) return send(request);
    return new Promise((done, failed) => {
      if (waiting.length === 0) setTimeout(flush, gather);
      waiting.push({ request, path: url.pathname + url.search, done, failed });
    });
  };
}
