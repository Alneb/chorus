// Which playlist's sharing panel, rules, or place at ListenBrainz, are open: any menu can open them, the playlist's page draws them.
import type { Schemas } from "../api/client";

class Sharing {
  open: Schemas["PlaylistUid"] | undefined = $state();
}

export const sharing = new Sharing();
export const ruling = new Sharing();
export const keeping = new Sharing();
