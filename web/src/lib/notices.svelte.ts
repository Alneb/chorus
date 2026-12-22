// Short messages at the bottom of the window, gone after a few seconds.
import { messageOf } from "./data";

export interface Offer {
  label: string;
  act: () => Promise<void>;
}

class Notices {
  text = $state("");
  /** What can still be done about it: "Undo". */
  offer: Offer | undefined = $state.raw();
  #timer: ReturnType<typeof setTimeout> | undefined;

  say(text: string, offer?: Offer): void {
    this.text = text;
    this.offer = offer;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(this.clear, offer === undefined ? 5000 : 9000);
  }

  readonly clear = (): void => {
    this.text = "";
    this.offer = undefined;
  };

  /** Run something the user asked for; say so when it fails. */
  readonly attempt = (what: Promise<unknown>): void => {
    what.catch((e: unknown) => {
      this.say(messageOf(e));
    });
  };

  readonly accept = (): void => {
    const act = this.offer?.act;
    this.clear();
    if (act !== undefined) this.attempt(act());
  };
}

export const notices = new Notices();
