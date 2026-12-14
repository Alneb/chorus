// Where the music plays (Chorus Connect, docs/design/CONNECT.md): the picker's rules, pure.
// The picker itself is `pickDevice` in actions.ts.
import type { Device } from "../player/types";

/** This one first, as Spotify's "Connect to a device" sheet does, then the others by name. */
export function deviceOrder(devices: readonly Device[]): Device[] {
  return devices.toSorted((a, b) => Number(b.here) - Number(a.here) || a.name.localeCompare(b.name));
}

/** The device the controls act on, named for a button. */
export function playingOn(devices: readonly Device[], elsewhere: boolean): string {
  return devices.find((d) => d.chosen)?.name ?? (elsewhere ? "Another device" : "This device");
}
