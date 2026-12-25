<script lang="ts">
  // A guest's start page: what they played, collected and saved themselves, and a radio from it. Nothing here is of
  // the library (docs/design/GUESTS.md).
  import { MediaQuery } from "svelte/reactivity";
  import { changes } from "../lib/changes.svelte";
  import { heardLately, monthsSongs } from "../lib/data";
  import { albumCard, guestAlbums } from "../lib/guestAlbums";
  import { notices } from "../lib/notices.svelte";
  import type { Me } from "../lib/session";
  import { playRadioAround } from "../lib/ui/actions";
  import FoundOne from "../lib/ui/FoundOne.svelte";
  import Greeting from "../lib/ui/Greeting.svelte";
  import GuestStart from "../lib/ui/GuestStart.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import MostPlayed from "../lib/ui/MostPlayed.svelte";
  import YourWeek from "../lib/ui/YourWeek.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import { yourItems } from "../lib/ui/you";

  const { me }: { me: Me } = $props();
  const small = new MediaQuery("max-width: 720px");

  /** A guest's radio starts from a song they reached: the last one they played. */
  async function radio(): Promise<void> {
    const [last] = await heardLately(1);
    if (last === undefined) notices.say("Play a song first: the radio starts from what you played last.");
    else await playRadioAround(last.id);
  }
</script>

<Greeting>
  <button type="button" class="go" title="Goes on from the song you played last" onclick={() => { notices.attempt(radio()); }}><Icon name="mix" />Start a radio</button>
  {#if small.current}
    <button type="button" class="round" aria-haspopup="menu" aria-label="You: settings, this device" onclick={(e) => { menu.open(e, yourItems(me, true)); }}><Icon name="settings" size={22} /></button>
  {/if}
</Greeting>

<GuestStart />

<div class="pair">
  <Load extra on={changes.history} load={monthsSongs}>
    {#snippet children(songs)}
      {#if songs.length > 0}<MostPlayed title="Most played this month" {songs} alone />{/if}
    {/snippet}
  </Load>
  <YourWeek statistics={false} />
</div>

<Load extra on={changes.library} load={guestAlbums}>
  {#snippet children(albums)}
    {#if albums.length > 0}
      <h2>Your albums</h2>
      <div class="grid">{#each albums.slice(0, 12).map(albumCard) as card (card.to)}<FoundOne {card} />{/each}</div>
    {/if}
  {/snippet}
</Load>

<style>
  h2 {
    padding: 14px 28px 8px;
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
    gap: 20px 44px;
    padding: 14px 28px;
  }
  @media (max-width: 720px) {
    .pair,
    h2 {
      padding-inline: 18px;
    }
  }
</style>
