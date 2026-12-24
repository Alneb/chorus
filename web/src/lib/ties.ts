// How two artists belong together, in words: as the page of either of them says it.
import type { Schemas } from "./api/client";

type Kind = Schemas["ArtistRelationKind"];

/** Read from this artist to the other, and from the other to this one. */
const TIES: Record<Kind, [string, string]> = {
  member_of: ["Member of", "Members"], subgroup_of: ["Part of", "Smaller groups"], renamed_to: ["Later called", "Formerly"],
  founder_of: ["Founded", "Founded by"], supporting_musician_of: ["Plays with", "Supporting musicians"], tribute_to: ["Tribute to", "Tributes"],
  collaboration: ["Collaboration of", "Collaborations"], is_person: ["Is", "Also known as"], spin_off: ["Spun off from", "Spin-offs"],
};

export const tieName = (r: { kind: Kind; outgoing: boolean }): string => TIES[r.kind][r.outgoing ? 0 : 1];

export interface TieChoice { key: string; kind: Kind; outgoing: boolean; label: string }

const KINDS = ["member_of", "is_person", "renamed_to", "subgroup_of", "spin_off", "founder_of", "supporting_musician_of", "collaboration", "tribute_to"] as const satisfies readonly Kind[];

/** What can be said of two artists. */
export const TIE_CHOICES: readonly TieChoice[] = KINDS.flatMap((kind) =>
  [true, false].map((outgoing) => ({ key: `${kind} ${outgoing ? "to" : "from"}`, kind, outgoing, label: tieName({ kind, outgoing }) })));
