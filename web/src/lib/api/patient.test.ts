import assert from "node:assert/strict";
import { test } from "node:test";
import { patient, wait } from "./patient.ts";

const at = (path: string, method = "GET"): Request => new Request(`http://chorus.test${path}`, { method });

void test("a refused read goes again, a change doesn't", async () => {
  const asked: string[] = [];
  const answers = [429, 429, 200];
  const ask = patient(
    (r) => {
      asked.push(r.method);
      return Promise.resolve(new Response(null, { status: r.method === "GET" ? (answers.shift() ?? 200) : 429 }));
    },
    () => Promise.resolve(),
  );
  assert.equal((await ask(at("/a"))).status, 200);
  assert.equal((await ask(at("/b", "POST"))).status, 429);
  assert.deepEqual(asked, ["GET", "GET", "GET", "POST"]);
});

void test("a page's reads go a few at a time, and all of them go", async () => {
  let now = 0;
  let most = 0;
  const ask = patient(async () => {
    most = Math.max(most, ++now);
    await new Promise((done) => setTimeout(done, 1));
    now--;
    return new Response(null, { status: 200 });
  });
  const all = await Promise.all(Array.from({ length: 40 }, (_, i) => ask(at(`/${String(i)}`))));
  assert.equal(all.length, 40);
  assert.equal(most, 8);
});

void test("the wait is the server's, else longer each time", () => {
  assert.equal(wait(1, "2", 0), 2000);
  assert.equal(wait(1, null, 0), 500);
  assert.equal(wait(3, "soon", 0), 2000);
});

void test("a gateway that lost the server for a moment is asked again, what chorus says itself is not", async () => {
  const page = (): Response => new Response("be right back", { status: 503, headers: { "content-type": "text/html" } });
  const own = (): Response => Response.json({ error: "off" }, { status: 503 });
  const tried = async (answers: Response[], method = "GET"): Promise<[number, number]> => {
    let asked = 0;
    const ask = patient(() => Promise.resolve(answers[asked++] ?? new Response(null, { status: 200 })), () => Promise.resolve());
    return [(await ask(at("/a", method))).status, asked];
  };
  assert.deepEqual(await tried([page()]), [200, 2]);
  assert.deepEqual(await tried([page(), page(), page(), page()]), [503, 3], "it is really away");
  assert.deepEqual(await tried([own()]), [503, 1]);
  assert.deepEqual(await tried([page()], "POST"), [503, 1]);
});
