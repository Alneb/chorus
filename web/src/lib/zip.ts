// The files in a ZIP archive, as shops send an album. Only its list is read here; a file's bytes when they are needed.

/** Something to send: a file of this device, or one in an archive, which is taken out when its turn comes. */
export interface Music {
  readonly name: string;
  readonly size: number;
  /** Its bytes, where it isn't a file itself. */
  readonly take?: () => Promise<Blob>;
}

export interface Packed extends Music {
  /** The folder in the archive; "" at its top. */
  readonly folder: string;
}

/** The end of an archive: its last record, and a note of at most 64 KiB behind that. */
const END = 22 + 0xffff;
/** The longest list read. An album's is a few KiB. */
const LONGEST = 32 * 1024 * 1024;
/** Of a value that is written elsewhere, as it doesn't fit. */
const LARGE = 0xffffffff;

const viewOf = async (file: Blob, from: number, to: number): Promise<DataView> => new DataView(await file.slice(from, to).arrayBuffer());
const large = (v: DataView, at: number): number => Number(v.getBigUint64(at, true));
const broken = (): Error => new Error("This ZIP file is damaged or incomplete.");

/** Where the list is, and how long. */
async function list(zip: Blob): Promise<{ at: number; length: number }> {
  const start = Math.max(0, zip.size - END);
  const end = await viewOf(zip, start, zip.size);
  let i = end.byteLength - 22;
  while (i >= 0 && end.getUint32(i, true) !== 0x06054b50) i--;
  if (i < 0) throw broken();
  const found = { length: end.getUint32(i + 12, true), at: end.getUint32(i + 16, true) };
  if (found.at !== LARGE && found.length !== LARGE) return found;
  // A large archive: a second record, whose place stands before this one.
  if (i < 20 || end.getUint32(i - 20, true) !== 0x07064b50) throw broken();
  const at = large(end, i - 12);
  const more = await viewOf(zip, at, at + 56);
  if (more.byteLength < 56 || more.getUint32(0, true) !== 0x06064b50) throw broken();
  return { length: large(more, 40), at: large(more, 48) };
}

/** The bytes of one file: as they are, or inflated. */
async function taken(zip: Blob, at: number, packed: number, size: number, deflated: boolean): Promise<Blob> {
  const head = await viewOf(zip, at, at + 30);
  if (head.byteLength < 30 || head.getUint32(0, true) !== 0x04034b50) throw broken();
  const from = at + 30 + head.getUint16(26, true) + head.getUint16(28, true);
  const bytes = zip.slice(from, from + packed);
  const whole = deflated ? await new Response(bytes.stream().pipeThrough(new DecompressionStream("deflate-raw"))).blob().catch(() => { throw broken(); }) : bytes;
  if (whole.size !== size) throw broken();
  return whole;
}

/** Every file in the archive that can be taken out; hidden ones and those behind a password are left out. */
export async function unpacked(zip: Blob): Promise<Packed[]> {
  const { at, length } = await list(zip);
  if (length > LONGEST) throw new Error("This ZIP file holds too many files.");
  const v = await viewOf(zip, at, at + length);
  if (v.byteLength < length) throw broken();
  const text = new TextDecoder();
  const files: Packed[] = [];
  for (let i = 0; i + 46 <= v.byteLength;) {
    if (v.getUint32(i, true) !== 0x02014b50) throw broken();
    const [flags, method] = [v.getUint16(i + 8, true), v.getUint16(i + 10, true)];
    let [packed, size, head] = [v.getUint32(i + 20, true), v.getUint32(i + 24, true), v.getUint32(i + 42, true)];
    const [named, extra, note] = [v.getUint16(i + 28, true), v.getUint16(i + 30, true), v.getUint16(i + 32, true)];
    const name = i + 46;
    const next = name + named + extra + note;
    if (next > v.byteLength) throw broken();
    for (let x = name + named; x + 4 <= name + named + extra; x += 4 + v.getUint16(x + 2, true)) {
      if (v.getUint16(x, true) !== 1) continue;
      // Those that didn't fit, in this order.
      let y = x + 4;
      const fits = (n: number): number => {
        if (n !== LARGE) return n;
        if (y + 8 > name + named + extra) throw broken();
        y += 8;
        return large(v, y - 8);
      };
      [size, packed, head] = [fits(size), fits(packed), fits(head)];
    }
    const path = text.decode(new Uint8Array(v.buffer, v.byteOffset + name, named)).split(/[/\\]/);
    const called = path.pop() ?? "";
    const hidden = path[0] === "__MACOSX" || [...path, called].some((p) => p.startsWith("."));
    if (called !== "" && !hidden && (flags & 1) === 0 && (method === 0 || method === 8)) {
      files.push({ name: called, folder: path.join("/"), size, take: () => taken(zip, head, packed, size, method === 8) });
    }
    i = next;
  }
  return files;
}
