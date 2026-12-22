// Every theme, light and dark, must stay readable: text 4.5:1 on its ground (WCAG AA).
import { readFileSync } from 'node:fs';

const css = readFileSync(new URL('../src/styles/tokens.css', import.meta.url), 'utf8');
const read = (block) => Object.fromEntries([...block.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
const derived = css.indexOf('\n:root,\n');
const first = css.indexOf("[data-theme-name='lamplight']");
const base = read(css.slice(first, css.indexOf('\n}', first)) + css.slice(derived, css.indexOf('\n}', derived)));
const themes = {};
for (const m of css.matchAll(/data-theme-name='(\w+)'\](?:,\n:root)? \{([^}]+)\}/g)) themes[m[1]] = { ...base, ...read(m[2]) };

// What stands on the ground around the page has its own colours under the same names (`.ground`).
const ground = read(css.slice(css.indexOf('\n.ground {'), css.indexOf('}', css.indexOf('\n.ground {'))));
for (const [name, t] of Object.entries(themes)) themes[`${name}'s ground`] = { ...t, ...ground };

const hex = (h) => {
  const s = h.length === 4 ? [...h.slice(1)].map((c) => c + c).join('') : h.slice(1);
  return [0, 2, 4].map((i) => parseInt(s.slice(i, i + 2), 16) / 255);
};
const linear = (c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const apply = (m, v) => m.map((r) => r.reduce((s, x, i) => s + x * v[i], 0));
const toLab = (rgb) =>
  apply([[0.2104542553, 0.793617785, -0.0040720468], [1.9779984951, -2.428592205, 0.4505937099], [0.0259040371, 0.7827717662, -0.8086757660]],
    apply([[0.4122214708, 0.5363325363, 0.0514459929], [0.2119034982, 0.6806995451, 0.1073969566], [0.0883024619, 0.2817188376, 0.6299787005]], rgb).map(Math.cbrt));
const fromLab = (lab) =>
  apply([[4.0767416621, -3.3077115913, 0.2309699292], [-1.2684380046, 2.6097574011, -0.3413193965], [-0.0041960863, -0.7034186147, 1.707614701]],
    apply([[1, 0.3963377774, 0.2158037573], [1, -0.1055613458, -0.0638541728], [1, -0.0894841775, -1.291485548]], lab).map((x) => x ** 3));

function colour(t, name, dark) {
  const v = t[name];
  const both = /^light-dark\((#\w+), (#\w+)\)$/.exec(v);
  if (both) return hex(both[dark ? 2 : 1]).map(linear);
  if (v.startsWith('#')) return hex(v).map(linear);
  const alias = /^var\(--([\w-]+)\)$/.exec(v);
  if (alias) return colour(t, alias[1], dark);
  const mix = /^color-mix\(in oklab, var\(--([\w-]+)\) (\d+)%, var\(--([\w-]+)\)\)$/.exec(v);
  if (!mix) throw new Error(`--${name}: can't read ${v}`);
  const [a, b, p] = [toLab(colour(t, mix[1], dark)), toLab(colour(t, mix[3], dark)), Number(mix[2]) / 100];
  return fromLab(a.map((x, i) => x * p + b[i] * (1 - p)));
}
const light = (c) => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
const ratio = (a, b) => (Math.max(light(a), light(b)) + 0.05) / (Math.min(light(a), light(b)) + 0.05);

const pairs = [['ink', 'panel'], ['ink-soft', 'panel'], ['accent', 'panel'], ['ink-soft', 'card'], ['accent', 'card'], ['on-fill', 'fill']];
let bad = 0;
for (const [name, t] of Object.entries(themes))
  for (const dark of [false, true])
    for (const [a, b] of pairs) {
      if (b === 'card' && name.endsWith('ground')) continue; // Cards lie on the page only.
      const r = ratio(colour(t, a, dark), colour(t, b, dark));
      if (r < 4.5) bad++;
      if (r < 4.5 || process.argv.includes('--all')) console.log(`${r < 4.5 ? 'FAIL' : 'ok  '} ${name} ${dark ? 'dark' : 'light'}: ${a} on ${b} ${r.toFixed(1)}`);
    }
console.log(`${Object.keys(themes).length / 2} themes checked, ${bad} unreadable pair(s)`);
process.exit(bad ? 1 : 0);
