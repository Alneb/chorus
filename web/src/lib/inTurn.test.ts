// Requests about one thing go one after the other. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { InTurn } from "./inTurn.ts";

void test("one thing's requests wait for each other, another's don't, and a refusal holds nothing up", async () => {
  const turns = new InTurn();
  const said: string[] = [];
  const ask = (what: string, ms: number, fails = false) => async (): Promise<string> => {
    said.push(`> ${what}`);
    await new Promise((r) => setTimeout(r, ms));
    said.push(what);
    if (fails) throw new Error(what);
    return what;
  };
  const first = turns.run("a", ask("love", 30, true));
  const second = turns.run("a", ask("unlove", 1));
  const other = turns.run("b", ask("rate", 1));
  await Promise.all([assert.rejects(first, /love/), turns.over("a")]);
  assert.equal(said.at(-1), "unlove", "over once the last of them is answered");
  await turns.over("never asked");
  assert.deepEqual([await second, await other], ["unlove", "rate"]);
  assert.deepEqual(said, ["> love", "> rate", "rate", "love", "> unlove", "unlove"]);
});
