// How to shuffle is the person's setting: the server keeps it, and a player shows it.
import { api } from "../api/client";
import { must } from "../data";
import type { Shuffler } from "./types";

/** Shown at once; what was chosen before comes back when it can't be saved. */
export async function chooseShuffler(player: { shuffler: Shuffler }, how: Shuffler): Promise<void> {
  const was = player.shuffler;
  player.shuffler = how;
  try {
    must(await api.PATCH("/api/me/settings", { body: { shuffle_algorithm: how } }));
  } catch (e) {
    player.shuffler = was;
    throw e;
  }
}
