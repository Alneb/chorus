<script lang="ts">
  // The CD in this computer's drive: its album, and its songs once they are asked for.
  import { drive } from "../drive.svelte";
  import { clock, count } from "../format";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  drive.start();
  const first = $derived(drive.songs[0]?.track);
  const artist = $derived(drive.songs.every((s) => s.track.artist === first?.artist) ? first?.artist : "Various artists");
  let open = $state(false);
</script>

{#if drive.trouble !== undefined}
  <section><p>The CD in the drive: {drive.trouble} <button type="button" class="these" onclick={() => { void drive.look(); }}>Try again</button></p></section>
{:else if first !== undefined}
  <section aria-label="The CD in the drive">
    <div class="disc">
      <span class="pic"><Cover url={first.cover_url} name={first.album} size={92} /></span>
      <div class="names">
        <h2 class="cut">{first.album}</h2>
        <p class="cut">{artist} · CD · {count(drive.songs.length, "song")}</p>
        {#if drive.tell !== undefined}<p><a href={drive.tell} target="_blank" rel="noreferrer">Name this CD on MusicBrainz</a></p>{/if}
      </div>
      <button type="button" class="go" onclick={() => { notices.attempt(drive.play()); }}><Icon name="play" fill />Play</button>
      <button type="button" class="quiet" aria-expanded={open} onclick={() => { open = !open; }}>Songs</button>
    </div>
    {#if open}
      <ol>
        {#each drive.songs as { number, track: t }, i (number)}
          <li><button type="button" class="song-row" class:now={player.track?.id === t.id} onclick={() => { notices.attempt(drive.play(i)); }}>
            <small class="figures">{number}</small><b class="cut title">{t.title}</b><small class="figures">{clock(t.duration_ms)}</small>
          </button></li>
        {/each}
      </ol>
    {/if}
  </section>
{/if}

<style>
  section {
    padding: 4px 28px 14px;
  }
  .disc {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 16px;
  }
  .pic {
    width: 92px;
  }
  .names {
    flex: 1 1 200px;
    min-width: 0;
  }
  p {
    color: var(--ink-soft);
  }
  ol {
    margin: 10px -8px 0;
  }
  li button {
    display: grid;
    grid-template-columns: 24px 1fr auto;
    align-items: center;
    gap: 13px;
    width: 100%;
    min-height: 44px;
    padding: 0 8px;
    border-radius: var(--radius-control);
  }
</style>
