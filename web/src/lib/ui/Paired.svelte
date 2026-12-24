<script lang="ts">
  // What a player sent beside the song chorus takes it for, how the two differ, and the answers.
  import type { Snippet } from "svelte";
  import type { Schemas } from "../api/client";
  import type { Track } from "../data";
  import { ago, clock, count, format, streams } from "../format";
  import { told } from "../besides";
  import { player } from "../player";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import SongNames from "./SongNames.svelte";
  interface Sent { key: string; text: Schemas["TextDto"]; listens: number; last_at?: number }
  interface Props {
    /** Every text taken for this song. */
    sent: readonly Sent[];
    song: Track | undefined;
    /** Said in the song's place when there is none. */
    none?: Snippet;
    acts: Snippet;
  }
  const { sent, song, none, acts }: Props = $props();
  const list = new Intl.ListFormat("en");
  const length = (ms: number | null | undefined): string => (ms === null || ms === undefined || ms === 0 ? "" : clock(ms));
  const first = $derived(sent[0]);
  const from = $derived(song === undefined ? undefined : streams(song));
  const how = $derived(song === undefined || first === undefined ? undefined : told(first.text, song));
</script>

<li>
  <div class="sent">
    <small class="soft">Your history says</small>
    {#each sent as s (s.key)}
      <span class="what"><b>{s.text.title}</b>
        <span>{[s.text.artist, s.text.release ?? "", length(s.text.duration_ms)].filter((x) => x !== "").join(" · ")}</span>
        <small class="soft">{count(s.listens, "listen")}{s.last_at === undefined ? "" : `, last ${ago(s.last_at)}`}</small></span>
    {/each}
  </div>
  <div class="song">
    {#if song !== undefined}
      <button type="button" class="pic" aria-label="Play {song.title}" onclick={() => { player.play({ kind: "tracks" }, [song.id]); }}><Cover url={song.cover_url} name={song.album} size={64} /><span class="p"><Icon name="play" fill size={13} /></span></button>
      <div class="what">
        <small class="soft">chorus took it for {from === undefined ? "your file" : `a stream from ${from}`}</small>
        <SongNames t={song} />
        <small class="soft">{[length(song.duration_ms), song.codec_known === false ? "" : format(song)].filter((x) => x !== "").join(" · ")}</small>
        {#if how !== undefined}<small>{#if how.differs.length > 0}<b>{list.format(how.differs)}</b>{#if how.agrees.length > 0}<span class="soft">; same {list.format(how.agrees)}</span>{/if}{:else}<span class="soft">Same {list.format(how.agrees)}</span>{/if}</small>{/if}
      </div>
    {:else}<p>{@render none?.()}</p>{/if}
  </div>
  <div class="acts">{@render acts()}</div>
</li>

<style>
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr) auto;
    gap: 10px 24px;
    align-items: center;
    padding: 14px 0;
    border-bottom: 1px solid var(--line);
  }
  .sent,
  .what {
    display: grid;
    gap: 2px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .sent {
    gap: 6px;
  }
  .song {
    display: grid;
    grid-template-columns: 64px minmax(0, 1fr);
    gap: 14px;
    align-items: center;
  }
  .song > p {
    grid-column: 1 / -1;
  }
  .soft,
  p {
    color: var(--ink-soft);
  }
  .pic {
    position: relative;
  }
  .p {
    position: absolute;
    inset-inline-end: 4px;
    bottom: 4px;
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    background: var(--panel);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    justify-content: end;
  }
  @media (max-width: 900px) {
    li {
      grid-template-columns: minmax(0, 1fr);
    }
    .acts {
      justify-content: start;
    }
  }
</style>
