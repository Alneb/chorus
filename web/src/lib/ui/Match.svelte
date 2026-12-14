<script lang="ts">
  // A playlist's song that has no place here yet, in the row of any other: playing it finds it. A
  // best guess says so, and a person may say which song it really is.
  import type { Schemas } from "../api/client";
  import type { Entry, Track } from "../data";
  import { clock, provider } from "../format";
  import { placed } from "../found";
  import { notices } from "../notices.svelte";
  import { find, match } from "../playlists";
  import Choose from "./tidy/Choose.svelte";
  import StreamRow from "./StreamRow.svelte";
  const { id, entry, mine }: { id: Schemas["PlaylistUid"]; entry: Entry; mine: boolean } = $props();
  type Offer = Schemas["RemoteHitDto"];

  const h = $derived(entry.hints);
  let open = $state(false);
  let offers: readonly Offer[] = $state.raw([]);
  let said = $state("");
  const words = $derived([h.artist, h.title].filter((x) => typeof x === "string").join(" "));

  const ANSWERS: Record<Schemas["EntryLookup"], string> = {
    found: "", unsure: "This is the best guess. Is it one of these?", no_name: "It has no title to look for: choose the song.",
    no_result: "No service has it: choose another song in its place.", no_provider: "No service answered. Try again later.",
  };

  async function fetch(): Promise<Track | undefined> {
    const found = await find(id, entry.id);
    said = ANSWERS[found.outcome];
    offers = found.offers;
    if (found.track !== null && found.track !== undefined) return found.track;
    const best = found.offers[0]?.hit;
    if (best !== null && best !== undefined) return placed(best);
    open = true;
    return undefined;
  }

  async function take(o: Offer): Promise<void> {
    if (o.hit !== null && o.hit !== undefined) await match(id, entry.id, (await placed(o.hit)).recording);
  }
</script>

<StreamRow title={h.title ?? h.location ?? "Unnamed"} artists={h.artist ? [h.artist] : []} album={h.album} from="Looked up when played" cover={undefined}
  length={h.duration_ms} {fetch} doubt={mine && said !== "" ? () => { open = !open; } : undefined} />
{#if open}
  <li>
    <p role="status">{said}</p>
    {#each offers as o (o.provider + o.provider_ref)}
      <button type="button" class="pick" onclick={() => { notices.attempt(take(o)); }}><b class="cut">{o.title}</b><small class="cut">{o.artists.join(", ")} · {provider(o.provider)} · {clock(o.duration_ms)}</small></button>
    {/each}
    {#if mine}<Choose kind="recording" start={words} choose={(song) => { if (song.kind === "recording") notices.attempt(match(id, entry.id, song.id)); }} />{/if}
  </li>
{/if}

<style>
  li {
    padding: 4px 10px 12px 64px;
  }
  p {
    color: var(--ink-soft);
  }
</style>
