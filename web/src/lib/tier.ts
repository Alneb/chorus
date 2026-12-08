// Mirrors chorus_domain::asset::Tier. In M1 this file is generated from the Rust types (OpenAPI),
// never hand-written; it exists now to prove the strict toolchain on a real tagged union.

export type Tier = "library" | "trial" | "stream" | "unavailable";

/** The badge shown beside a track. Exhaustive: a new tier fails to compile until it is labelled. */
export function tierLabel(tier: Tier): string {
  switch (tier) {
    case "library":
      return "In your library";
    case "trial":
      return "On trial";
    case "stream":
      return "Streaming";
    case "unavailable":
      return "Not playable";
    default: {
      const unreachable: never = tier;
      return unreachable;
    }
  }
}
