// Trouble told to the person's own server, where whoever runs it reads it: by itself, or written by them.
import { api } from "./api/client";
import { inApp } from "./app";
import { mustBeDone, Refused } from "./data";
import { browserName } from "./browserName";
import { notices, type Offer } from "./notices.svelte";
import { isMistake, lastSteps, step, Suggesting, Telling } from "./steps";
import { ask } from "./ui/ask.svelte";

declare const __VERSION__: string;

const telling = new Telling();
const suggesting = new Suggesting();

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

/** Worth a report: a mistake of the program, here or in the server. No network, a service that doesn't answer and a
 *  refusal are not. */
export function isFault(e: unknown): boolean {
  return isMistake(e) || (e instanceof Refused && e.status === 500);
}

/** "Report it", beside a notice that is shown anyway; `undefined` when they were asked lately. */
export function suggestion(said: string): Offer | undefined {
  return suggesting.may(said) ? { label: "Report it", act: () => reportProblem(said) } : undefined;
}

/** What nobody caught: something on the page may not have happened, and nothing said so. */
function uncaught(e: unknown): void {
  mistaken(e);
  if (!isMistake(e) || notices.text !== "") return;
  const offer = suggestion(`${e.name}: ${e.message}`);
  if (offer !== undefined) notices.say("Something went wrong in chorus.", offer);
}

/** From now on what nobody caught is told. */
export function watchForMistakes(): void {
  window.addEventListener("error", (e) => { uncaught(e.error); });
  window.addEventListener("unhandledrejection", (e) => { uncaught(e.reason); });
  notices.failed = (e, said) => {
    mistaken(e);
    return isFault(e) ? suggestion(said) : undefined;
  };
}

/** "Report a problem"; `about`: what failed, which they may send as it is. */
export async function reportProblem(about?: string): Promise<void> {
  const what = await ask.name({
    title: "Report a problem",
    text: "What went wrong, and what did you expect? What the app did just before goes along. It is sent to this chorus server only.",
    action: "Send",
    name: about === undefined ? "" : `${about}\n`,
    what: "What went wrong",
    long: true,
  });
  if (what === undefined) return;
  await send("person", what);
  notices.say("Thank you. Whoever runs this server can read it now.");
}
