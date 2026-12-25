// The YouTube cookies somebody pastes, as the cookies.txt the server takes.

const YEAR = 365 * 24 * 3600;
/** Cookies a signed-in browser sends to YouTube; without one of them the others are a stranger's. */
const SIGNED_IN = ["LOGIN_INFO", "SID", "__Secure-1PSID", "__Secure-3PSID"];

/**
 * What was pasted as a cookies.txt: such a file as it is, or the cookies of one request to YouTube, as the browser's tools
 * copy it (“Copy as cURL”) or as the text of its `Cookie` header. `undefined`: no cookies of somebody signed in.
 */
export function cookieFile(pasted: string, now: number): string | undefined {
  const lines = pasted.split(/\r?\n/u).map(tabs);
  if (lines.some((l) => l.split("\t").length === 7)) return `${lines.join("\n")}\n`;
  const pairs = header(pasted).split(";").map((p) => p.trim()).filter((p) => p.indexOf("=") > 0);
  const named = pairs.map((p): [string, string] => [p.slice(0, p.indexOf("=")), p.slice(p.indexOf("=") + 1)]);
  if (!named.some(([name]) => SIGNED_IN.includes(name))) return undefined;
  const until = String(Math.floor(now / 1000) + YEAR);
  return `${named.map(([name, value]) => [".youtube.com", "TRUE", "/", "TRUE", until, name, value].join("\t")).join("\n")}\n`;
}

/** A line of a cookies.txt whose tabs became spaces on the way. */
function tabs(line: string): string {
  if (line.includes("\t")) return line;
  const parts = line.trim().split(/\s+/u);
  return parts.length === 7 && /^(?:TRUE|FALSE)$/iu.test(parts[1] ?? "") && /^(?:TRUE|FALSE)$/iu.test(parts[3] ?? "") ? parts.join("\t") : line;
}

function header(pasted: string): string {
  // For Windows' command line every special character has a ^ before it.
  const text = pasted.includes('^"') ? pasted.replace(/\^(?<c>.)/gu, "$<c>") : pasted;
  const quoted = /(?:-b|--cookie)\s+\$?(?<q>['"])(?<cookies>.*?)\k<q>/su.exec(text) ?? /(?:-H|--header)\s+\$?(?<q>['"])cookie:\s*(?<cookies>.*?)\k<q>/isu.exec(text);
  return (quoted?.groups?.["cookies"] ?? text.replace(/^\s*cookie:/iu, "")).replace(/\s*\n\s*/gu, "");
}
