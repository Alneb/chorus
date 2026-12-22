// Which playlist some songs go into: one dialog, opened by any menu (AddHost draws it).
import type { Track } from "../data";

class Adding {
  tracks: readonly Track[] | undefined = $state.raw();
}

export const adding = new Adding();
