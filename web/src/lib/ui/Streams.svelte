<script lang="ts" module>
  import type { FoundCard } from "../found";
  export interface Shared {
    albums: readonly FoundCard[];
    artists: readonly FoundCard[];
    /** How many songs the library doesn't have. */
    songs: number;
  }
</script>

<script lang="ts">
  // Songs, albums and artists from the stream sources. Playing a song gives it a place on the
  // server; no file is kept.
  import { onDestroy } from "svelte";
  import { api, type Schemas } from "../api/client";
  import { must, type Track } from "../data";
  import { provider } from "../format";
  import { isLink } from "../searched";
  import { placed } from "../found";
  import { serviceTrouble } from "../trouble";
  import { arranged, OWN, sameSong, trackKeys, type Choice, type Keys } from "../view";
  import FoundCards from "./FoundCards.svelte";
  import Load from "./Load.svelte";
  import StreamRow from "./StreamRow.svelte";

  type Hit = Schemas["RemoteHitDto"];
  /** A service that said nothing for this long isn't waited for. */
  const SLOW_MS = 18_000;
  /** `mine`: the library's answers to the same words, which stand above and aren't repeated here: these
   *  songs go on in that list. */
  const { q, mine = [], artists = [], choice = OWN, share }: { /** Takes the albums and artists, to stand among the library's own. */ share?: (found: Shared) => void; q: string; mine?: readonly Track[]; artists?: readonly string[]; choice?: Choice } = $props();
  const plain = (s: string): string => s.trim().toLocaleLowerCase();

  type Found = Schemas["DiscoverSearch"];
  /** Answered as soon as one more of the services has, than the `answered` that had. */
  const ask = async (words: string, answered: number): Promise<Found> => {
    const r = must(await api.GET("/api/discover/search", { params: { query: { q: words, limit: 12, wait_ms: 6000, answered } } }));
    if (words === q) share?.({ albums: cards(r.hits, "album"), artists: cards(people(r.hits), "artist"), songs: r.hits.filter(fresh).length });
    return r;
  };
  const load = async (): Promise<Found> => {
    const words = q;
    const r = await ask(words, 0);
    if (late(r).length > 0) void wait(words, r);
    return r;
  };

  const named = (of: Found["providers"]): string => of.map((p) => provider(p.provider)).join(", ");
  const late = (r: Found): Found["providers"] => r.providers.filter((p) => p.outcome === "late");
  const failed = (r: Found): Found["providers"] => r.providers.filter((p) => p.outcome !== "ok" && p.outcome !== "late");
  /** The answer once the slow ones are in, for the words it belongs to. */
  let fuller: { words: string; found: Found } | undefined = $state.raw();
  let waiting = $state(false);
  let gone = false;
  onDestroy(() => { gone = true; });
  /** The server goes on asking the slow ones and keeps what they say: the same question gets it. */
  async function wait(words: string, first: Found): Promise<void> {
    waiting = true;
    const since = Date.now();
    let had = first;
    while (Date.now() - since < SLOW_MS) {
      if (gone || words !== q) return;
      const found = await ask(words, had.providers.length - late(had).length).catch(() => undefined);
      if (words !== q || found === undefined) break;
      had = found;
      fuller = { words, found };
      if (late(found).length === 0) break;
    }
    if (words === q) waiting = false;
  }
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
  {#snippet children(first)}
    {@const r = fuller?.words === q ? fuller.found : first}
    {@const slow = late(r)}
    {@const songs = arranged(r.hits.filter(fresh), keys, choice)}
    {#if share === undefined}
      <FoundCards title="Albums" cards={cards(r.hits, "album")} row />
      <FoundCards title="Artists" cards={cards(people(r.hits), "artist")} row round />
    {/if}
    {#if share === undefined}<h3>Songs</h3>{/if}
    <div class="song-box">
    <ul>
      {#each songs as h, i (ref(h))}
        <StreamRow rank={mine.length + i + 1} title={h.title} artists={h.artists} explicit={h.explicit} album={h.album} mark={h.provider} note={[h.provider, ...new Set((h.also ?? []).map((a) => a.provider))].filter((p, i, all) => all.indexOf(p) === i).map(provider).join(", ")} cover={h.cover_url} length={h.duration_ms}
          fetch={() => placed(h.hit ?? "")} />
      {:else}
        {#if mine.length === 0 && !(isLink(q) && (r.hits.length > 0 || slow.length > 0 || failed(r).length > 0))}
          <li>{r.providers.length === 0 ? "No songs found. This server has no stream sources." : isLink(q) ? "Nothing found at this link." : "No songs found."}</li>
        {/if}
      {/each}
    </ul>
    </div>
    {#if slow.length > 0}<p role="status">{waiting ? `Still asking ${named(slow)}…` : `${named(slow)} didn’t answer in time.`}</p>{/if}
    {#each failed(r) as p (p.provider)}<p>{serviceTrouble(provider(p.provider), p.message)}</p>{/each}
  {/snippet}
</Load>

<style>
  h3 {
    padding: 14px var(--side) 6px;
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
    padding: 0 var(--side) 14px;
    font-size: var(--size-small);
  }
  /* As the library's rows on a phone: without their number. */
  @container songs (max-width: 559.98px) {
    ul {
      padding-inline: 8px;
    }
    ul :global(li.ranked) {
      grid-template-columns: 40px minmax(0, 1fr) 40px 40px;
    }
    ul :global(.rank) {
      display: none;
    }
  }
</style>
