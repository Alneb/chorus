// Runs a command and, when it fails, turns what failed into GitHub annotations: the gate stage that
// failed, compile errors, a build script's panic, failing tests, else the output's tail. Annotations
// can be read through the API without a sign-in, unlike a job's log.
// Usage (in a workflow step): node docs/scripts/ci-annotate.mjs <command> [args…]
// Adapted from Atlas's scripts/dev/ci-annotate.mjs (same author, AGPL-3.0-or-later; docs/CREDITS.md).

import { spawn } from "node:child_process";

const MAX = 10; // GitHub keeps at most 10 error annotations per step

const [cmd, ...args] = process.argv.slice(2);
if (!cmd) { console.error("usage: ci-annotate.mjs <command> [args…]"); process.exit(2); }

const plain = (s) => s.replace(/\x1b\[[0-9;]*[A-Za-z]/g, "");
const data = (s) => s.replace(/%/g, "%25").replace(/\r/g, "%0D").replace(/\n/g, "%0A");
const prop = (s) => data(s).replace(/:/g, "%3A").replace(/,/g, "%2C");

/** @typedef {{ title: string, body: string, file?: string, line?: number }} Finding */

/** rustc's `error[E…]: msg` / `error: msg`, with the ` --> file:line:col` that follows. */
function compileErrors(lines) {
  /** @type {Finding[]} */
  const out = [];
  lines.forEach((l, i) => {
    const m = /^error(\[E\d+\])?: (.*)$/.exec(l);
    if (!m || /^(aborting|could not compile|test failed)/.test(m[2])) return;
    const block = [l];
    for (let j = i + 1; j < lines.length && j < i + 25 && !/^(error|warning)(\[|:)/.test(lines[j]); j++) block.push(lines[j]);
    const at = block.map((b) => /^\s*--> (.+?):(\d+):\d+/.exec(b)).find(Boolean);
    out.push({ title: `rustc${m[1] ?? ""}: ${m[2]}`.slice(0, 200), body: block.join("\n"), file: at?.[1], line: at ? +at[2] : undefined });
  });
  return out;
}

/** cargo's `failed to run custom build command for `x``, with the stderr it shows. */
function buildScripts(lines) {
  const out = [];
  lines.forEach((l, i) => {
    const m = /failed to run custom build command for `([^`]+)`/.exec(l);
    if (m) out.push({ title: `build script: ${m[1]}`, body: lines.slice(i, i + 40).join("\n") });
  });
  return out;
}

/** libtest's `---- name stdout ----` blocks, up to the next block or the `failures:` list. */
function failingTests(lines) {
  const out = [];
  lines.forEach((l, i) => {
    const m = /^---- (.+?) stdout ----$/.exec(l);
    if (!m) return;
    const block = [];
    for (let j = i + 1; j < lines.length && !/^(---- .+ ----|failures:)$/.test(lines[j]); j++) block.push(lines[j]);
    const at = block.map((b) => /panicked at (.+?):(\d+):\d+/.exec(b)).find(Boolean);
    out.push({ title: `test ${m[1]}`, body: block.slice(0, 40).join("\n"), file: at?.[1], line: at ? +at[2] : undefined });
  });
  return out;
}

/** gate.sh names each stage (`== gate: <stage>`): the last one named before the failure is the one that failed. */
function gateStage(lines) {
  const stages = lines.filter((l) => l.startsWith("== gate: ") && l !== "== gate: PASS");
  return stages.length ? [{ title: `gate stage failed: ${stages[stages.length - 1].slice(9)}`, body: stages.join("\n") }] : [];
}

function annotate(findings, tail) {
  const shown = findings.length ? findings : [{ title: `${cmd} failed`, body: tail }];
  for (const f of shown.slice(0, MAX - 1)) {
    const where = f.file ? `file=${prop(f.file.replace(/\\/g, "/"))},line=${f.line},` : "";
    console.log(`::error ${where}title=${prop(f.title)}::${data(f.body)}`);
  }
  if (shown.length >= MAX) console.log(`::error title=${prop(`and ${shown.length - MAX + 1} more`)}::${data(tail)}`);
}

const child = spawn(cmd, args, { stdio: ["inherit", "pipe", "pipe"] });
let text = "";
for (const s of [child.stdout, child.stderr]) {
  const sink = s === child.stdout ? process.stdout : process.stderr;
  s.on("data", (b) => { sink.write(b); text += b; });
}
child.on("error", (e) => { console.log(`::error title=${prop(`${cmd} did not start`)}::${data(e.message)}`); process.exit(127); });
child.on("close", (code, signal) => {
  if (code !== 0) {
    const lines = plain(text).split(/\r?\n/);
    annotate([...gateStage(lines), ...compileErrors(lines), ...buildScripts(lines), ...failingTests(lines)], lines.slice(-40).join("\n"));
  }
  process.exit(code ?? (signal ? 1 : 0));
});
