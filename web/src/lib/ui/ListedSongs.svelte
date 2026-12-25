<script lang="ts">
  // The songs of a full album list: here already, on a service, or still to be found. A song nobody
  // is sure about shows what the services have for it, and a person chooses.
  import type { Track } from "../data";
  import { discHeads } from "../discs";
  import { clock, format, provider } from "../format";
  import { best, placed, playListed, type Listed, type Offer } from "../found";
  import { changes } from "../changes.svelte";
  import { offline } from "../offline.svelte";
  import { notices } from "../notices.svelte";
  import type { Source } from "../player";
  import { unanswered } from "../trouble";
  import DiscHead from "./DiscHead.svelte";
  import StreamRow from "./StreamRow.svelte";
  /** `source`: the album, when it is here. `ranked`: songs of many albums, each with its cover and its
   *  place in the list; `loose`: their covers alone, and a song plays by itself. `shown`: how many of them; all play. `only`: which of them; all play.
   *  `discs`: an album in its own order, where each disc has a heading. */
  interface Props { tracks: readonly Listed[]; cover: string | null | undefined; source?: Source; ranked?: boolean; loose?: boolean; shown?: number; only?: (t: Listed) => boolean; discs?: boolean }
  const { tracks, cover, source = { kind: "tracks" }, ranked = false, loose = false, shown, only, discs = false }: Props = $props();
  const heads = $derived(discs ? discHeads(tracks, only) : undefined);

  /** `open`: a person is choosing. Closed, only the row's “?” tells there is something to choose. */
  interface Choice { offers: readonly Offer[]; said: string; open: boolean }
  let choices: Record<string, Choice> = $state.raw({});
  const key = (t: Listed, i: number): string => `${String(i)} ${t.title}`;

  const ASK = "This is the best guess. Is it one of these?";
  const NOTHING: Record<string, string> = {
    no_result: "No service has this song.",
    no_name: "This song has no artist to look for.",
  };

  async function fetch(t: Listed, at: string): Promise<Track | undefined> {
    const got = await best(t);
    if ("track" in got) {
      if (got.others.length > 0) guessed(at, got.others);
      return got.track;
    }
    choices = { ...choices, [at]: { offers: got.offers, said: got.outcome === "no_provider" ? unanswered(got.why) : (NOTHING[got.outcome] ?? ASK), open: true } };
    return undefined;
  }

  function guessed(at: string, offers: readonly Offer[]): void {
    choices = { ...choices, [at]: { offers, said: ASK, open: false } };
  }

  function ask(at: string, choice: Choice): void {
    choices = { ...choices, [at]: { ...choice, open: !choice.open } };
  }

  /** "because you play Burial"; by the same artist, their other song is named. */
  function why({ artists, because: b }: Listed): { says: string; all: string } | undefined {
    if (b === undefined || b === null) return undefined;
    const same = artists.some((a) => a.toLowerCase() === b.artist.toLowerCase());
    return { says: `because you play ${same ? b.title : b.artist}`, all: `Because you play ${b.title} by ${b.artist}` };
  }

  function play(from: number): void {
    const one = tracks[from];
    const list = loose && one !== undefined && !offline.away ? [one] : tracks;
    notices.attempt(playListed(list, { source, from: tracks === list ? from : 0, guessed: (t, others) => { guessed(key(t, tracks.indexOf(t)), others); } }));
  }

  async function take(o: Offer): Promise<void> {
    if (o.hit === null || o.hit === undefined) return;
    await placed(o.hit);
    choices = {};
    changes.saw("library");
  }
</script>

<div class="song-box">
<ul>
  {#each tracks.slice(0, shown) as t, i (key(t, i))}
    {#if only?.(t) ?? true}
    {@const at = key(t, i)}
    {@const choice = choices[at]}
    {@const disc = heads?.get(i)}
    {#if disc !== undefined}<li class="disc"><DiscHead {disc} /></li>{/if}
    <StreamRow title={t.title} artists={t.artists} explicit={t.explicit} {...ranked ? { rank: i + 1 } : loose ? {} : { number: t.number ?? null }} mark={t.play.kind === "ours" ? t.play.track.streamed : "some"} {...t.play.kind === "ours" ? { note: format(t.play.track) } : {}} cover={t.cover_url ?? cover} why={why(t)}
      length={t.duration_ms} placed={t.play.kind === "ours" ? t.play.track : undefined} fetch={() => fetch(t, at)} start={() => { play(i); }} doubt={choice !== undefined && choice.offers.length > 0 ? () => { ask(at, choice); } : undefined} />
    {#if choice?.open === true}
      <li>
        <p role="status">{choice.said}</p>
        {#each choice.offers as o (o.provider + o.provider_ref)}
          <button type="button" class="pick" onclick={() => { notices.attempt(take(o)); }}>
            <b class="cut">{o.title}</b><small class="cut">{[o.artists.join(", "), o.album ?? "", provider(o.provider), clock(o.duration_ms)].filter((x) => x !== "").join(" · ")}</small>
          </button>
        {/each}
      </li>
    {/if}
    {/if}
  {/each}
</ul>
</div>

<style>
  ul {
    padding: 0 18px 24px;
  }
  li {
    padding: 4px 10px 12px 64px;
  }
  .disc {
    display: flex;
    align-items: center;
    height: 48px;
    padding: 0 10px;
  }
  p {
    color: var(--ink-soft);
  }
  @container songs (max-width: 559.98px) {
    ul {
      padding-inline: 8px;
    }
  }
</style>
