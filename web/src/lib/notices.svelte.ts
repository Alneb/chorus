// Short messages at the bottom of the window, gone after a few seconds.
import { messageOf } from "./data";

class Notices {
  text = $state("");
  #timer: ReturnType<typeof setTimeout> | undefined;

  say(text: string): void {
    this.text = text;
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => {
      this.text = "";
    }, 5000);
  }

  /** Run something the user asked for; say so when it fails. */
  readonly attempt = (what: Promise<unknown>): void => {
    what.catch((e: unknown) => {
      this.say(messageOf(e));
    });
  };
}

export const notices = new Notices();
