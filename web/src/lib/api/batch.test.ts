import assert from "node:assert/strict";
import { test } from "node:test";
import { batched } from "./batch.ts";

const get = (path: string): Request => new Request(`http://chorus.test${path}`);
const line = (i: number, status: number, body: unknown): string => `{"i":${String(i)},"status":${String(status)},"body":${JSON.stringify(body)}}\n`;

void test("reads of one moment are one request, each with its own answer", async () => {
  const sent: string[] = [];
  const ask = batched(async (r) => {
    sent.push(`${r.method} ${new URL(r.url).pathname}`);
    if (r.method === "GET") return new Response("[]");
    const asked = await r.text();
    assert.equal(asked, JSON.stringify({ get: ["/api/a?x=1", "/api/b", "/api/c"] }));
    // In another order, with a line break where the network cut it.
    const text = line(2, 404, { error: "no “c”" }) + line(0, 200, { n: 1 }) + line(1, 204, null);
    const bytes = new TextEncoder().encode(text);
    return new Response(new ReadableStream({ start(c) { c.enqueue(bytes.slice(0, 40)); c.enqueue(bytes.slice(40)); c.close(); } }));
  }, 0);
  const [a, b, c, slow] = await Promise.all([ask(get("/api/a?x=1")), ask(get("/api/b")), ask(get("/api/c")), ask(get("/api/discover/home"))]);
  assert.deepEqual([a.status, await a.json()], [200, { n: 1 }]);
  assert.deepEqual([b.status, b.body], [204, null]);
  assert.deepEqual([c.status, await c.json()], [404, { error: "no “c”" }]);
  assert.equal(slow.status, 200);
  assert.deepEqual(sent.sort(), ["GET /api/discover/home", "POST /api/batch"]);
});

void test("an older server, a lone read and an answer cut short are asked for by themselves", async () => {
  const sent: string[] = [];
  let batch = (): Response => new Response(null, { status: 404 });
  const ask = batched((r) => {
    sent.push(r.method);
    return Promise.resolve(r.method === "POST" ? batch() : new Response("1"));
  }, 0);
  const two = async (): Promise<void> => {
    const all = await Promise.all([ask(get("/api/a")), ask(get("/api/b"))]);
    assert.ok(all.every((x) => x.ok));
  };
  await ask(get("/api/a"));
  assert.deepEqual(sent.splice(0), ["GET"]);
  await two();
  assert.deepEqual(sent.splice(0), ["POST", "GET", "GET"]);
  await two();
  assert.deepEqual(sent.splice(0), ["GET", "GET"], "a server without batches is not asked twice");

  batch = () => new Response(line(0, 200, 1));
  const fresh = batched((r) => {
    sent.push(r.method);
    return Promise.resolve(r.method === "POST" ? batch() : new Response("1"));
  }, 0);
  const all = await Promise.all([fresh(get("/api/a")), fresh(get("/api/b"))]);
  assert.ok(all.every((x) => x.ok));
  assert.deepEqual(sent, ["POST", "GET"], "only the one that is missing");
});

void test("without the server every read fails", async () => {
  const ask = batched(() => Promise.reject(new TypeError("offline")), 0);
  const all = await Promise.allSettled([ask(get("/api/a")), ask(get("/api/b"))]);
  assert.ok(all.every((x) => x.status === "rejected"));
});
