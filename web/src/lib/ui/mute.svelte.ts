// Silence at one press, and back to how loud it was.
import { player } from "../player";

/** How loud it gets when nobody knows how loud it was. */
const USUAL = 60;

class Mute {
  #before = USUAL;
  readonly on = $derived(player.volume === 0);
  toggle(): void {
    if (this.on) player.setVolume(this.#before);
    else {
      this.#before = player.volume;
      player.setVolume(0);
    }
  }
}
export const mute = new Mute();
