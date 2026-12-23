// Which of a song's files and streams plays, when it has several (COPY-RULES.md): for everything,
// or only for one artist or album.
import { api, type Schemas } from "./api/client";
import { must, mustBeDone } from "./data";

export type Rule = Schemas["CopyRuleDto"];
export type Target = Schemas["RuleTargetDto"];
export type Wish = "lossless" | "smallest" | "stream";

export const WISHES: readonly (readonly [Wish, string])[] = [["lossless", "Lossless files first"], ["smallest", "The smallest file"], ["stream", "A stream, not my files"]];

export const rules = async (): Promise<Rule[]> => must(await api.GET("/api/copy-rules"));

function same(a: Target, b: Target): boolean {
  if (a.level === "artist") return b.level === "artist" && a.artist === b.artist;
  if (a.level === "album") return b.level === "album" && a.album === b.album;
  if (a.level === "edition") return b.level === "edition" && a.edition === b.edition;
  return b.level === "all";
}

/** The rule for exactly this on this network (`any`: whatever the network). */
export const ruleFor = (all: readonly Rule[], target: Target, network: Rule["network"] = "any"): Rule | undefined => all.find((r) => r.network === network && same(r.target, target));

export async function drop(rule: Rule): Promise<void> {
  mustBeDone(await api.DELETE("/api/copy-rules/{id}", { params: { path: { id: rule.id } } }));
}

export async function wish(target: Target, prefer: Wish, network: Rule["network"] = "any"): Promise<void> {
  must(await api.PUT("/api/copy-rules", { body: { target, prefer, network } }));
}

export function told(r: Rule): string {
  switch (r.prefer) {
    case "codec": return `${r.codec.toUpperCase()} files first`;
    case "provenance": return `Files from: ${r.provenance.replaceAll("_", " ")}`;
    case "lossless":
    case "smallest":
    case "stream": return WISHES.find(([w]) => w === r.prefer)?.[1] ?? r.prefer;
  }
}
