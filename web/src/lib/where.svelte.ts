import { offline } from "./offline.svelte";
import { prefs, WHERES, type Where } from "./prefs.svelte";
import { standing } from "./standing.svelte";

/** The parts of the library there are to choose from: a guest has no files on the server, and a browser keeps no music. */
export const wheres = (): readonly Where[] => WHERES.filter((w) => (w === "device" ? offline.available : w !== "server" || !standing.guest));

/** The part the lists show: the one chosen, where there is such a part. Away from the server only this device's music plays. */
export const whereNow = (): Where => (offline.available && offline.away ? "device" : wheres().includes(prefs.where) ? prefs.where : "all");
