// Which playlist's sharing panel is open: any menu can open it, the playlist's page draws it.
import type { Schemas } from "../api/client";

class Sharing {
  open: Schemas["PlaylistUid"] | undefined = $state();
}

export const sharing = new Sharing();
