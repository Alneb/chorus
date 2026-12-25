// Requests that respect a busy server: a page opens a dozen at once, and the gate in front of a
// server may allow so many a second. A few go at a time; one refused for being too many (429) waits
// and goes again, so the page never shows it. So does one that what stands in front of the server answered itself,
// because it lost the server for a moment.

/** At once, at most. */
const TOGETHER = 8;
const TRIES = 4;
/** For an answer of a gateway: soon, as a server that is really away is to be said so. */
const GATEWAY_TRIES = 3;

/** How long to wait before try number `n` (the first again is 1): what the server asked, else longer
    each time, spread a little so that a page's requests don't return together. */
export function wait(n: number, asked: string | null, chance: number): number {
  const seconds = asked === null ? Number.NaN : Number(asked);
  const base = Number.isFinite(seconds) && seconds >= 0 ? Math.min(seconds, 30) * 1000 : 500 * 2 ** (n - 1);
  return Math.round(base + chance * 400);
}

/** A gateway's own error page: what chorus answers itself is JSON. */
const byGateway = (answer: Response): boolean =>
  [502, 503, 504].includes(answer.status) && !(answer.headers.get("content-type") ?? "").includes("json");

export function patient(send: (request: Request) => Promise<Response>, pause = (ms: number) => new Promise<void>((done) => setTimeout(done, ms))): (request: Request) => Promise<Response> {
  let going = 0;
  const line: (() => void)[] = [];
  const enter = async (): Promise<void> => {
    if (going < TOGETHER) {
      going++;
      return;
    }
    // Whoever leaves hands its place over, so `going` stays.
    await new Promise<void>((go) => line.push(go));
  };
  const leave = (): void => {
    const next = line.shift();
    if (next === undefined) going--;
    else next();
  };
  return async (request) => {
    // Only a read waits in line and is repeated: a change goes at once, and once.
    if (request.method !== "GET" && new URL(request.url).pathname !== "/api/batch") return send(request);
    for (let n = 1; ; n++) {
      await enter();
      let answer: Response;
      try {
        answer = await send(request.clone());
      } finally {
        leave();
      }
      if (n >= (byGateway(answer) ? GATEWAY_TRIES : answer.status === 429 ? TRIES : 0)) return answer;
      await pause(wait(n, answer.headers.get("retry-after"), Math.random()));
    }
  };
}
