import assert from "node:assert/strict";
import { test } from "node:test";
import { opened, picked, sorted, type Chosen } from "./uploads.ts";

const of = (folder: string, ...names: string[]): Chosen[] => names.map((name) => ({ folder, file: new File(["x"], name) }));

void test("an album's songs are sent in order, and what belongs to them after", () => {
  const { groups, left } = sorted(of("/A", "10 b.flac", "2 a.FLAC", "2 a.lrc", "cover.jpg", "back.jpg", "rip.log", "notes.txt", "x.exe"));
  assert.equal(groups.length, 1);
  assert.deepEqual(groups[0]?.songs.map((f) => f.name), ["2 a.FLAC", "10 b.flac"]);
  assert.deepEqual(groups[0].beside.map((b) => [b.file.name, b.song.name]), [["2 a.lrc", "2 a.FLAC"], ["rip.log", "2 a.FLAC"], ["cover.jpg", "2 a.FLAC"]]);
  assert.equal(left, 3);
});

void test("a picture is the cover only when it is clear whose", () => {
  const beside = (files: Chosen[]): string[] => sorted(files).groups.flatMap((g) => g.beside.map((b) => b.file.name));
  assert.deepEqual(beside(of("/A", "a.mp3", "scan.png")), ["scan.png"]);
  assert.deepEqual(beside(of("/A", "a.mp3", "1.png", "2.png")), []);
  assert.deepEqual(beside(of("", "a.mp3", "cover.png")), []);
});

void test("folders without songs, empty files and hidden ones are left alone", () => {
  assert.deepEqual(sorted([...of("/Scans", "cover.jpg"), { folder: "", file: new File([], "a.mp3") }]), { groups: [], left: 2 });
  const chosen = [".DS_Store", "a.mp3"].map((name) => Object.assign(new File(["x"], name), { webkitRelativePath: "A/B/" + name }));
  assert.deepEqual(picked(chosen).map((c) => [c.file.name, c.folder]), [["a.mp3", "A/B"]]);
});

void test("an archive that can't be read says so, and the rest goes on", async () => {
  const { files, why } = await opened([...of("/A", "a.mp3"), ...of("", "album.zip")]);
  assert.deepEqual(files.map((f) => f.file.name), ["a.mp3"]);
  assert.match(why ?? "", /^album\.zip: .*damaged/);
});
