// Which playlist's sharing panel, or rules, are open: any menu can open them, the playlist's page draws them.
import type { Schemas } from "../api/client";

class Sharing {
  open: Schemas["PlaylistUid"] | undefined = $state();
}

export const sharing = new Sharing();
export const ruling = new Sharing();
