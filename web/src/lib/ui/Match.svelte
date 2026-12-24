<script lang="ts">
  // Which song a line of a playlist is, when nobody could tell: what the services have, or one of the library.
  import { Dialog } from "bits-ui";
  import type { Schemas } from "../api/client";
  import { messageOf, type Entry } from "../data";
  import { clock, provider } from "../format";
  import { placed } from "../found";
  import { notices } from "../notices.svelte";
  import { find, match } from "../playlists";
  import { unanswered } from "../trouble";
  import Choose from "./tidy/Choose.svelte";
  type Offer = Schemas["RemoteHitDto"];
  type Found = Awaited<ReturnType<typeof find>>;
  /** `found`: what was asked already, else it is asked now. */
  const { id, entry, found, mine, close }: { id: Schemas["PlaylistUid"]; entry: Entry; found?: Found | undefined; mine: boolean; close: () => void } = $props();

  const h = $derived(entry.hints);
  const words = $derived([h.artist, h.title].filter((x) => typeof x === "string").join(" "));
  const answer = $derived(found ?? find(id, entry.id));

  const ANSWERS: Record<Exclude<Schemas["EntryLookup"], "no_provider">, string> = {
    found: "This is the best guess. Is it one of these?", unsure: "This is the best guess. Is it one of these?", no_name: "It has no title to look for: choose the song.",
    no_result: "No service has it: choose another song in its place.",
  };

  async function take(o: Offer): Promise<void> {
    if (o.hit === null || o.hit === undefined) return;
    await match(id, entry.id, (await placed(o.hit)).recording);
    close();
  }

  async function choose(song: Schemas["RecordingUid"]): Promise<void> {
    await match(id, entry.id, song);
    close();
  }
</script>

<Dialog.Root bind:open={() => true, (open) => { if (!open) close(); }}>
  <Dialog.Portal>
    <Dialog.Overlay class="palette-behind" />
    <Dialog.Content class="ask-dialog" aria-describedby={undefined}>
      <div class="match">
        <Dialog.Title level={2} class="ask-title">Which song is it?</Dialog.Title>
        <p><b>{h.title ?? h.location ?? "Unnamed"}</b>{#if h.artist}<br />{h.artist}{/if}</p>
        {#await answer}
          <p class="soft" role="status">Looking for it…</p>
        {:then f}
          <p class="soft" role="status">{f.outcome === "no_provider" ? unanswered(f.why) : ANSWERS[f.outcome]}</p>
          {#if mine && f.offers.length > 0}
            <ul>
              {#each f.offers as o (o.provider + o.provider_ref)}
                <li><button type="button" class="pick" onclick={() => { notices.attempt(take(o)); }}><b class="cut">{o.title}</b><small class="cut">{o.artists.join(", ")} · {provider(o.provider)} · {clock(o.duration_ms)}</small></button></li>
              {/each}
            </ul>
          {/if}
        {:catch e}
          <p class="soft" role="status">{messageOf(e)}</p>
        {/await}
        {#if mine}<Choose kind="recording" start={words} choose={(song) => { if (song.kind === "recording") notices.attempt(choose(song.id)); }} />{/if}
        <div class="acts"><button type="button" class="quiet" onclick={close}>Close</button></div>
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  .match {
    display: grid;
    gap: 14px;
    max-height: 66vh;
    padding: 24px;
    overflow-y: auto;
  }
  .soft {
    color: var(--ink-soft);
  }
  .acts {
    display: flex;
    justify-content: flex-end;
  }
</style>
