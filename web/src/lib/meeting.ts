/**
 * What the server says on a new connection before it recognises this device. It takes every new connection for a new
 * device at first, and shows that one "another device plays" though that device is this one: a paused song was let go
 * of, and began again from its start. So the player's news waits until this device is among those the server lists.
 */
export class Meeting<View> {
  #me: number | undefined;
  #player: View | undefined;

  welcome(endpoint: number): void {
    this.#me = endpoint;
  }

  player(view: View): void {
    this.#player = view;
  }

  /** The devices there are: who this one is and what was said of the player, once it is among them. */
  devices(ids: readonly number[]): { me: number; player: View | undefined } | undefined {
    return this.#me !== undefined && ids.includes(this.#me) ? { me: this.#me, player: this.#player } : undefined;
  }
}
