// Short messages at the bottom of the window, gone after a few seconds.
import { messageOf } from "./data";
import { step } from "./steps";

export interface Offer {
  label: string;
  act: () => Promise<void>;
}

class Notices {
  text = $state("");
  /** What can still be done about it: "Undo". */
  offer: Offer | undefined = $state.raw();
  #timer: ReturnType<typeof setTimeout> | undefined;
  /** Hears what failed beside the person, and may offer to report it (report.ts). */
  failed: (e: unknown, said: string) => Offer | undefined = () => undefined;
  readonly #sending = new WeakSet<HTMLFormElement>();

  say(text: string, offer?: Offer): void {
    step(`said: ${text}`);
    this.text = text;
    this.offer = offer;
    this.go();
  }

  /** It stays while the pointer or the focus is on it, and as long as it takes to read. */
  readonly stay = (): void => {
    clearTimeout(this.#timer);
  };
  readonly go = (): void => {
    this.stay();
    this.#timer = setTimeout(this.clear, Math.max(this.offer === undefined ? 5000 : 9000, this.text.length * 75));
  };

  /** Take back what was just done, while the notice still offers it. */
  undo(): boolean {
    if (this.offer?.label !== "Undo") return false;
    this.accept();
    return true;
  }

  readonly clear = (): void => {
    this.stay();
    this.text = "";
    this.offer = undefined;
  };

  /** Run something the user asked for; say so when it fails. `waits`: what is said until it is done, when
   *  that takes long enough to wonder whether the click was taken. */
  readonly attempt = (what: Promise<unknown>, waits?: string): void => {
    const timer = waits === undefined ? undefined : setTimeout(() => { this.say(waits); this.stay(); }, 300);
    what.catch((e: unknown) => {
      const said = messageOf(e);
      this.say(said, this.failed(e, said));
    }).finally(() => {
      clearTimeout(timer);
      if (waits !== undefined && this.text === waits) this.clear();
    });
  };

  /** [`attempt`] for a switch or a list that saves at once: when that fails it goes back to what it `was`.
   *  Svelte wouldn't: for it the value never changed. */
  readonly save = (control: HTMLInputElement | HTMLSelectElement, was: boolean | string | number, what: Promise<unknown>): void => {
    this.attempt(what.catch((e: unknown) => {
      if (control instanceof HTMLInputElement && typeof was === "boolean") control.checked = was;
      else control.value = String(was);
      throw e;
    }));
  };

  /** [`attempt`] for a form: pressed again before the answer is here, it isn't sent twice. The second would make
   *  another of the same, or be told that the name is taken. */
  readonly submit = (e: SubmitEvent & { currentTarget: HTMLFormElement }, send: () => Promise<unknown>): void => {
    e.preventDefault();
    const form = e.currentTarget;
    if (this.#sending.has(form)) return;
    this.#sending.add(form);
    this.attempt(send().finally(() => { this.#sending.delete(form); }));
  };

  readonly accept = (): void => {
    const act = this.offer?.act;
    this.clear();
    if (act !== undefined) this.attempt(act());
  };
}

export const notices = new Notices();
