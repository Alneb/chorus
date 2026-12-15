// The browser's part in a Connect session, by the examples the apps answer too. `npm test`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { next, whose, type Act, type Seat, type SeatEvent } from "./seat.ts";

interface Example {
  about: string;
  steps: [SeatEvent, Seat, Act | null][];
}

const shared = new URL("../../../../crates/chorus-client-core/tests/connect-examples.json", import.meta.url);
// eslint-disable-next-line @typescript-eslint/no-unsafe-assignment -- written for this test; a wrong shape fails it
const examples: Example[] = JSON.parse(readFileSync(shared, "utf8"));
for (const { about, steps } of examples) {
  void test(about, () => {
    let seat: Seat = "remote";
    for (const [event, want, act] of steps) {
      const got = next(seat, event);
      assert.deepEqual(got, [want, act], JSON.stringify({ seat, event }));
      seat = got[0];
    }
  });
}

void test("whose session it is", () => {
  assert.deepEqual(whose({ active: 1, epoch: 5 }, 1), { mine: 5 });
  assert.deepEqual(whose({ active: 1, moving_to: 2, epoch: 5 }, 1), { mine: 5 }, "until it answers");
  assert.equal(whose({ active: 2, moving_to: 1 }, 1), "arriving");
  assert.equal(whose({ active: 2 }, 1), "others");
  assert.equal(whose({ active: null }, 1), "nobodys");
  assert.equal(whose({ active: null }, undefined), "nobodys");
});
