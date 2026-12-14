<script lang="ts">
  // The player as a whole page: on a phone for the thumb, on a desktop cover beside words.
  import { formatFrom } from "../lib/format";
  import { player } from "../lib/player";
  import { href } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import Latin from "../lib/ui/Latin.svelte";
  import Heart from "../lib/ui/Heart.svelte";
  import NowPanel from "../lib/ui/NowPanel.svelte";
  import Position from "../lib/ui/Position.svelte";
  import Transport from "../lib/ui/Transport.svelte";
  const { phone }: { phone: boolean } = $props();
  const t = $derived(player.track);
</script>

<div class="now" class:phone>
  <div class="one">
    <div class="pic"><Cover url={t?.cover_url} name={t?.album ?? ""} size={560} /></div>
    <div class="song">
      <span>
        <h1>{t?.title ?? "Nothing playing"}{#if t !== undefined}<Latin text={t.title} line />{/if}</h1>
        {#if t !== undefined}
          <p>{#if t.artist_id === null || t.artist_id === undefined}{t.artist}{:else}<a href={href({ page: "artist", id: t.artist_id })}>{t.artist}</a>{/if}
            · <a href={href({ page: "album", id: t.album_id })}>{t.album}</a></p>
          {#if !phone}<small>{formatFrom(t)}</small>{/if}
        {/if}
      </span>
      {#if t !== undefined && phone}<Heart of={{ kind: "recording", id: t.recording }} title={t.title} />{/if}
    </div>
    {#if phone}
      <Position tall />
      <Transport big />
    {/if}
  </div>
  <div class="other"><NowPanel cover={false} big={!phone} /></div>
</div>

<style>
  .now {
    display: grid;
    grid-template-columns: minmax(0, 5fr) minmax(0, 6fr);
    gap: 36px;
    height: 100%;
    padding: 28px;
  }
  .pic {
    max-width: min(100%, 56vh);
    --cover-radius: 14px;
  }
  .song {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin: 20px 0 8px;
  }
  h1 {
    font-size: clamp(28px, 3vw, 46px);
  }
  p {
    margin-top: 5px;
    color: var(--ink-soft);
    font-size: 17px;
  }
  a:hover {
    text-decoration: underline;
  }
  .other {
    min-height: 0;
  }
  .phone {
    display: block;
    height: auto;
    padding: 20px 22px;
  }
  .phone .pic {
    max-width: 100%;
    --cover-radius: 22px;
  }
  .phone .one {
    display: grid;
    gap: 12px;
  }
  .phone .song {
    margin: 8px 0 0;
  }
  .phone .other {
    height: 72vh;
    margin: 24px -16px 0;
  }
</style>
