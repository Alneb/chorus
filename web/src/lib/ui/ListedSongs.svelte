<script lang="ts">
  // The songs of a full album list: here already, on a service, or still to be found. A song nobody
  // is sure about shows what the services have for it, and a person chooses.
  import type { Track } from "../data";
  import { clock, format, provider } from "../format";
  import { placed, playListed, sure, type Listed, type Offer } from "../found";
  import { changes } from "../changes.svelte";
  import { notices } from "../notices.svelte";
  import StreamRow from "./StreamRow.svelte";
  const { tracks, cover }: { tracks: readonly Listed[]; cover: string | null | undefined } = $props();

  interface Choice { offers: readonly Offer[]; said: string }
  let choices: Record<string, Choice> = $state.raw({});
  const key = (t: Listed, i: number): string => `${String(i)} ${t.title}`;

  const NOTHING: Record<string, string> = {
    no_result: "No service has this song.",
    no_provider: "No service answered. Try again later.",
    no_name: "This song has no artist to look for.",
  };

  async function fetch(t: Listed, at: string): Promise<Track | undefined> {
    const got = await sure(t);
    if ("track" in got) return got.track;
    choices = { ...choices, [at]: { offers: got.offers, said: NOTHING[got.outcome] ?? "Is it one of these?" } };
    return undefined;
  }

  async function take(o: Offer): Promise<void> {
    if (o.hit === null || o.hit === undefined) return;
    await placed(o.hit);
    choices = {};
    changes.saw("library");
  }
  const from = (t: Listed): string => (t.play.kind === "ours" ? format(t.play.track) : t.play.kind === "hit" ? "Streams" : "Looked up when played");
</script>

<ul>
  {#each tracks as t, i (key(t, i))}
    {@const at = key(t, i)}
    {@const choice = choices[at]}
    <StreamRow title={t.title} artists={t.artists} number={t.number ?? null} from={from(t)} {cover}
      length={t.duration_ms} placed={t.play.kind === "ours" ? t.play.track : undefined} fetch={() => fetch(t, at)} start={() => { notices.attempt(playListed(tracks.slice(i))); }} />
    {#if choice !== undefined}
      <li>
        <p role="status">{choice.said}</p>
        {#each choice.offers as o (o.provider + o.provider_ref)}
          <button type="button" class="pick" onclick={() => { notices.attempt(take(o)); }}>
            <b class="cut">{o.title}</b><small class="cut">{[o.artists.join(", "), o.album ?? "", provider(o.provider), clock(o.duration_ms)].filter((x) => x !== "").join(" · ")}</small>
          </button>
        {/each}
      </li>
    {/if}
  {/each}
</ul>

<style>
  ul {
    padding: 0 18px 24px;
  }
  li {
    padding: 4px 10px 12px 64px;
  }
  p {
    color: var(--ink-soft);
  }
</style>
