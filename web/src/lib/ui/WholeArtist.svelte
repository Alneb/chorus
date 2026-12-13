<script lang="ts">
  // Every album of an artist: the library's open there, the others in full from where they are.
  import type { Schemas } from "../api/client";
  import FoundCards from "./FoundCards.svelte";
  type Card = Schemas["AlbumCardDto"];
  /** `missing`: only the ones no file of is here. */
  const { albums, missing = false }: { albums: readonly Card[]; missing?: boolean } = $props();

  const single = (a: Card): boolean => a.album_type === "single" || a.album_type === "ep";
  const held = (a: Card): string => (a.held === 0 ? "" : a.tracks === null || a.tracks === undefined ? `${String(a.held)} here` : `${String(a.held)} of ${String(a.tracks)} here`);
  const cards = (of: readonly Card[]) =>
    of.filter((a) => !missing || a.held === 0).map((a) => ({
      to: a.ours === null || a.ours === undefined ? ({ page: "found", what: "album", at: a.at } as const) : ({ page: "album", id: a.ours } as const),
      title: a.title,
      note: [a.date?.slice(0, 4) ?? "", held(a)].filter((x) => x !== "").join(" · "),
      cover: a.cover_url,
    }));
</script>

<FoundCards title={missing ? "Albums you don’t have" : "Albums"} cards={cards(albums.filter((a) => !single(a)))} />
<FoundCards title={missing ? "Singles and EPs you don’t have" : "Singles and EPs"} cards={cards(albums.filter(single))} />
