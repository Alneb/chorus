<script lang="ts" module>
  import type { FoundCard } from "../found";
  export interface Shared {
    albums: readonly FoundCard[];
    artists: readonly FoundCard[];
  }
</script>

<script lang="ts">
  // Songs, albums and artists from the stream sources. Playing a song gives it a place on the
  // server; no file is kept.
  import { api, type Schemas } from "../api/client";
  import { must, type Track } from "../data";
  import { provider } from "../format";
  import { placed } from "../found";
  import { arranged, OWN, sameSong, trackKeys, type Choice, type Keys } from "../view";
  import FoundCards from "./FoundCards.svelte";
  import Load from "./Load.svelte";
  import StreamRow from "./StreamRow.svelte";

  type Hit = Schemas["RemoteHitDto"];
  /** `mine`: the library's answers to the same words, which stand above and aren't repeated here. */
  const { q, mine = [], artists = [], choice = OWN, share }: { /** Takes the albums and artists, to stand among the library's own. */ share?: (found: Shared) => void; q: string; mine?: readonly Track[]; artists?: readonly string[]; choice?: Choice } = $props();
  const plain = (s: string): string => s.trim().toLocaleLowerCase();

  const load = async (): Promise<Schemas["DiscoverSearch"]> => {
    const r = must(await api.GET("/api/discover/search", { params: { query: { q, limit: 12 } } }));
    share?.({ albums: cards(r.hits, "album"), artists: cards(people(r.hits), "artist") });
    return r;
  };
  const ref = (h: Hit): string => `${h.provider} ${h.provider_ref}`;
  const keys = (h: Hit): Keys => ({ title: h.title, artist: h.artists[0] ?? null, album: h.album ?? null, year: h.year ?? null, length: h.duration_ms ?? null });
  const fresh = (h: Hit): boolean => h.hit !== null && h.hit !== undefined && !mine.some((t) => sameSong(trackKeys(t), keys(h)));

  /** Each artist once, whoever has them: the page is chorus's own, by name. */
  const people = (hits: readonly Hit[]): Hit[] => {
    const seen = artists.map(plain);
    return hits.filter((h) => {
      if (h.kind !== "artist" || seen.includes(plain(h.title))) return false;
      seen.push(plain(h.title));
      return true;
    });
  };

  /** Albums (or artists) among the answers, as cards that open in full. */
  const cards = (hits: readonly Hit[], what: "album" | "artist") =>
    hits.filter((h) => h.kind === what).map((h) => ({
      to: { page: "found", what, at: what === "artist" ? `name:${h.title}` : `${h.provider}:${h.provider_ref}` } as const,
      title: h.title,
      note: [...(what === "album" ? [h.artists.join(", "), h.year === null || h.year === undefined ? "" : String(h.year), provider(h.provider)] : [])].filter((x) => x !== "").join(" · "),
      cover: h.cover_url,
    }));
</script>

<Load {load} waiting="Looking on the streaming services…">
  {#snippet children(r)}
    {@const songs = arranged(r.hits.filter(fresh), keys, choice)}
    {#if share === undefined}
      <FoundCards title="Albums" cards={cards(r.hits, "album")} row />
      <FoundCards title="Artists" cards={cards(people(r.hits), "artist")} row round />
    {/if}
    {#if mine.length === 0}<h3>Songs</h3>{/if}
    <ul>
      {#each songs as h (ref(h))}
        <StreamRow title={h.title} artists={h.artists} album={h.album} mark={h.provider} note={provider(h.provider)} cover={h.cover_url} length={h.duration_ms}
          fetch={() => placed(h.hit ?? "")} />
      {:else}
        {#if mine.length === 0}
          <li>{r.providers.length === 0 ? "No stream sources are set up on this server." : "Nothing found."}</li>
        {/if}
      {/each}
    </ul>
    {#each r.providers.filter((p) => p.outcome !== "ok") as p (p.provider)}
      <p>{provider(p.provider)} didn’t answer: {p.message ?? p.outcome}</p>
    {/each}
  {/snippet}
</Load>

<style>
  h3 {
    padding: 14px 28px 6px;
  }
  ul {
    padding: 0 18px 24px;
  }
  li,
  p {
    color: var(--ink-soft);
  }
  li {
    padding: 0 10px;
  }
  p {
    padding: 0 28px 14px;
    font-size: var(--size-small);
  }
</style>
