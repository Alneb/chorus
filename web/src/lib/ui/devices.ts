// Where the music plays (Chorus Connect, docs/design/CONNECT.md): the picker's rules, pure.
// The picker itself is `pickDevice` in actions.ts.
import type { Device, Freshness } from "../player/types";

/** This one first, as Spotify's "Connect to a device" sheet does, then the others by name. */
export function deviceOrder(devices: readonly Device[]): Device[] {
  return apart(devices.toSorted((a, b) => Number(b.here) - Number(a.here) || a.name.localeCompare(b.name) || a.id - b.id));
}

/** Devices of one name told apart by a number: two browsers on Linux are "Chrome on Linux" and "Chrome on Linux 2". */
function apart(devices: readonly Device[]): Device[] {
  const used = new Set<string>();
  return devices.map((d) => {
    let name = d.name;
    for (let n = 2; used.has(name); n++) name = `${d.name} ${String(n)}`;
    used.add(name);
    return { ...d, name };
  });
}

/** The device the controls act on, named for a button. */
export function playingOn(devices: readonly Device[], elsewhere: boolean): string {
  return devices.find((d) => d.chosen)?.name ?? (elsewhere ? "Another device" : "This device");
}

/** A device in the picker. */
export function deviceLabel(d: Device): string {
  return `${d.name}${d.here ? " (this one)" : ""}${d.reconnecting ? " (reconnecting…)" : ""}`;
}

/** Where the music is: the device, and what the player bar says when that isn't simply here and now. */
export function whereabouts(p: Where): { device: string; said: string | undefined } {
  return { device: playingOn(p.devices, p.elsewhere), said: remark(p) };
}

interface Where {
  devices: readonly Device[];
  elsewhere: boolean;
  movingTo: string | undefined;
  freshness: Freshness;
}

function remark(p: Where): string | undefined {
  if (p.movingTo !== undefined) return `Moving to ${p.movingTo}…`;
  if (p.freshness === "checking") return "Checking what plays…";
  if (p.elsewhere) return `Playing on ${playingOn(p.devices, true)}`;
  return p.freshness === "remembered" ? "From last time, offline" : undefined;
}
