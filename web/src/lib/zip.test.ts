import assert from "node:assert/strict";
import { test } from "node:test";
import { deflateRawSync } from "node:zlib";
import { unpacked } from "./zip.ts";

interface Put { name: string; bytes: string; deflated?: boolean; flags?: number; large?: boolean }

/** An archive of these files, as other programs write it. */
function zip(files: Put[], note = ""): Blob {
  const [bodies, heads]: [Buffer[], Buffer[]] = [[], []];
  let at = 0;
  for (const f of files) {
    const [name, whole] = [Buffer.from(f.name), Buffer.from(f.bytes)];
    const packed = f.deflated === true ? deflateRawSync(whole) : whole;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(name.length, 26);
    // Longer here than in the list, as some programs do.
    local.writeUInt16LE(4, 28);
    const extra = Buffer.alloc(f.large === true ? 28 : 0);
    if (f.large === true) {
      extra.writeUInt16LE(1, 0);
      extra.writeUInt16LE(24, 2);
      [whole.length, packed.length, at].forEach((n, i) => extra.writeBigUInt64LE(BigInt(n), 4 + i * 8));
    }
    const head = Buffer.alloc(46);
    head.writeUInt32LE(0x02014b50, 0);
    head.writeUInt16LE(f.flags ?? 0, 8);
    head.writeUInt16LE(f.deflated === true ? 8 : 0, 10);
    head.writeUInt32LE(f.large === true ? 0xffffffff : packed.length, 20);
    head.writeUInt32LE(f.large === true ? 0xffffffff : whole.length, 24);
    head.writeUInt16LE(name.length, 28);
    head.writeUInt16LE(extra.length, 30);
    head.writeUInt32LE(f.large === true ? 0xffffffff : at, 42);
    heads.push(head, name, extra);
    const body = Buffer.concat([local, name, Buffer.alloc(4), packed]);
    bodies.push(body);
    at += body.length;
  }
  const list = Buffer.concat(heads);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt32LE(list.length, 12);
  end.writeUInt32LE(at, 16);
  end.writeUInt16LE(note.length, 20);
  return new Blob([Buffer.concat([...bodies, list, end, Buffer.from(note)])]);
}

type Read = [folder: string, name: string, size: number, text: string | undefined];
const read = async (b: Blob): Promise<Read[]> =>
  Promise.all((await unpacked(b)).map(async (f): Promise<Read> => [f.folder, f.name, f.size, await (await f.take?.())?.text()]));

void test("an album comes out of its archive, stored or deflated", async () => {
  const album = zip([
    { name: "Ada Moor - Harbour - 01 Low Water.flac", bytes: "one" }, { name: "Scans/", bytes: "" },
    { name: "Scans/bäck.jpg", bytes: "x".repeat(500), deflated: true }, { name: "big.flac", bytes: "large", large: true },
  ], "bought at a shop");
  assert.deepEqual(await read(album), [
    ["", "Ada Moor - Harbour - 01 Low Water.flac", 3, "one"], ["Scans", "bäck.jpg", 500, "x".repeat(500)], ["", "big.flac", 5, "large"],
  ]);
});

void test("hidden files and those behind a password stay in it", async () => {
  const files = zip([{ name: "__MACOSX/a.mp3", bytes: "x" }, { name: "A/.b.mp3", bytes: "x" }, { name: "c.mp3", bytes: "x", flags: 1 }, { name: "d.mp3", bytes: "x" }]);
  assert.deepEqual((await read(files)).map((f) => f[1]), ["d.mp3"]);
});

void test("what is cut off or no archive says so", async () => {
  const whole = zip([{ name: "a.mp3", bytes: "abc" }]);
  await assert.rejects(unpacked(whole.slice(0, whole.size - 30)), /damaged/);
  await assert.rejects(unpacked(whole.slice(20)).then(async ([f]) => f?.take?.()), /damaged/);
  await assert.rejects(unpacked(new Blob(["no archive"])), /damaged/);
});
