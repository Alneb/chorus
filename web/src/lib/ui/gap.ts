/** A row whose song nobody could identify yet: it stands in its place, with the names it came with. */
export interface Gap {
  readonly gap: true;
  readonly id: string;
  readonly title: string;
  readonly artist: string;
  readonly album: string;
  readonly duration_ms: number | null;
  /** It is being looked for. */
  readonly busy: boolean;
  /** Looks for it, and plays it. */
  readonly play: () => void;
  readonly more?: ((e: MouseEvent) => void) | undefined;
}
