import assert from "node:assert/strict";
import test from "node:test";
import { joined } from "./refusals.ts";

interface Change {
  id: string;
  at: number;
  mark: { mark: string; scope: string; on: boolean; target: { kind: string; id: string } };
  undone_by?: string;
}
const change = (id: string, at: number, scope: string, artist = "a"): Change => ({ id, at, mark: { mark: "exclusion", scope, on: true, target: { kind: "artist", id: artist } } });
const ids = (events: Change[]): string[] => joined(events).map((r) => (r.twin === undefined ? r.event.id : `${r.event.id}+${r.twin.id}`));

void test("an artist refused is one row, and what was done apart stays apart", () => {
  const [hid, never] = [change("2", 1_100, "shuffle_radio"), change("1", 1_000, "recommendations")];
  assert.deepEqual(ids([change("3", 9_000, "shuffle_radio", "b"), hid, never]), ["3", "2+1"]);
  assert.deepEqual(ids([{ ...hid, at: 60_000 }, never]), ["2", "1"], "a minute later");
  assert.deepEqual(ids([{ ...hid, undone_by: "4" }, never]), ["2", "1"], "one half was taken back alone");
  assert.deepEqual(ids([{ ...hid, undone_by: "4" }, { ...never, undone_by: "5" }]), ["2+1"]);
  assert.deepEqual(ids([hid, { ...hid, id: "0" }]), ["2", "0"], "the same half twice");
});
