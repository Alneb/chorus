// Trouble told to the person's own server, where whoever runs it reads it: by itself, or written by them.
import { api } from "./api/client";
import { inApp } from "./app";
import { mustBeDone } from "./data";
import { browserName } from "./browserName";
import { notices } from "./notices.svelte";
import { isMistake, lastSteps, step, Telling } from "./steps";
import { ask } from "./ui/ask.svelte";

declare const __VERSION__: string;

const telling = new Telling();

async function send(kind: "auto" | "person", what: string, more = ""): Promise<void> {
  const detail = [`At ${window.location.pathname}`, lastSteps(), more].filter((part) => part !== "").join("\n");
  const app = `${inApp ? "Desktop" : "Web"} ${__VERSION__}, ${browserName()}`;
  mustBeDone(await api.POST("/api/reports", { body: { kind, what, detail, app } }));
}

/** Tell it without a word to the person. Without the server there is nobody to tell. */
export function trouble(what: string, more?: string): void {
  step(what);
  if (telling.may(what)) send("auto", what, more).catch(() => undefined);
}

function mistaken(e: unknown): void {
  if (isMistake(e)) trouble(`${e.name}: ${e.message}`, e.stack);
}

/** From now on what nobody caught is told. */
export function watchForMistakes(): void {
  window.addEventListener("error", (e) => { mistaken(e.error); });
  window.addEventListener("unhandledrejection", (e) => { mistaken(e.reason); });
  notices.failed = mistaken;
}

/** "Report a problem". */
export async function reportProblem(): Promise<void> {
  const what = await ask.name({
    title: "Report a problem",
    text: "What went wrong, and what did you expect? What the app did just before goes along. It is sent to this chorus server only.",
    action: "Send",
    name: "",
    what: "What went wrong",
    long: true,
  });
  if (what === undefined) return;
  await send("person", what);
  notices.say("Thank you. Whoever runs this server can read it now.");
}
