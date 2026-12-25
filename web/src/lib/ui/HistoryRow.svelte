<script lang="ts">
  // One listen: when, its cover (plays it), its names (each goes to its page), where it played from,
  // how long it is, whether a scrobble service still waits for it, its menu.
  import type { Schemas } from "../api/client";
  import { recording, track } from "../data";
  import { clock, day } from "../format";
  import { placed } from "../found";
  import { identify, itIsRight, linkText } from "../listening";
  import { notices } from "../notices.svelte";
  import { player } from "../player";
  import { begun } from "../player/latest";
  import { router } from "../router.svelte";
  import { chooseGuess, guessed, trackOf } from "../song";
  import { standing } from "../standing.svelte";
  import { menuAt } from "./actions";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import { albumTo, artistTo, songTo } from "./links";
  import { menu } from "./menu.svelte";
  import Source from "./Source.svelte";
  import To from "./To.svelte";
  import { words } from "./words.svelte";
  type Listen = Schemas["ListenDto"];
  interface Props {
    l: Listen;
    /** It stands under its day: the hour is enough. */
    byDay?: boolean;
    /** The listen whose song is being looked for, one at a time in the whole list. */
    looking: string | undefined;
    /** It was deleted. */
    gone: (l: Listen) => void;
  }
  let { l, byDay = false, looking = $bindable(), gone }: Props = $props();
  const id = $derived(l.recording);
  const guess = $derived(l.song);
  const t = $derived(trackOf(guess));
  const at = $derived(new Date(l.at));

  const ORIGINS = { played: "Played in chorus", external: "Played elsewhere, sent by a scrobbler", imported: "Imported from an export" } as const;

  const services = { listenbrainz: "ListenBrainz", lastfm: "Last.fm" } as const;

  /** Where a listen was not delivered yet, and why; nothing when every service has it. */
  function undelivered(l: Listen): string | undefined {
    const late = (l.deliveries ?? []).filter((d) => d.state !== "sent");
    const says = { pending: "waits to be sent", held: "is held until you sign in again", failed: "refused it", sent: "has it" } as const;
    return late.length === 0 ? undefined : late.map((d) => `${services[d.service]} ${says[d.state]}${d.reason ? ` (${d.reason})` : ""}`).join("; ");
  }

  /** What is known of how it was heard: the device, and how much of it. */
  function heard(l: Listen): string {
    const part = l.heard_ms ? `${clock(l.heard_ms)} heard` : "";
    const end = l.ended === "skipped" ? "then skipped" : l.ended === "completed" ? "to the end" : "";
    return [l.device ? `on ${l.device}` : "", [part, end].filter((x) => x !== "").join(", "), l.service ?? ""].filter((x) => x !== "").join(" · ");
  }

  /** The listen's menu: a linked one is its song's (plus delete); one known by words only (or by a
   *  best guess, which its “?” settles), its own. The song comes with the listen; only a server
   *  before `song` needs the second request. */
  async function choose(e: MouseEvent): Promise<void> {
    const at = menu.place(e);
    const song = l.recording;
    const sure = l.song?.kind === "sure" ? l.song.track : undefined;
    const id = sure?.id ?? (song === null || song === undefined || standing.guest ? undefined : (await recording(song)).appearances[0]?.track);
    if (id === undefined) menuAt(at, { kind: "listen", listen: l, gone: () => { gone(l); } });
    else menuAt(at, { kind: "songs", tracks: [sure ?? (await track(id))], place: { in: "listen", listen: l, gone: () => { gone(l); } } });
  }

  /** A listen known by name only: find its song, then do what a known one does. */
  async function find(then: "open" | "play"): Promise<void> {
    if (standing.guest) {
      words.type(`${l.artist} ${l.title}`);
      router.go({ page: "search" });
      return;
    }
    looking = l.id;
    const still = then === "play" ? begun() : undefined;
    try {
      const { track, offers } = await identify(l.key);
      if (still?.() === false) return;
      if (track !== null && track !== undefined) {
        if (then === "open") router.go({ page: "song", id: track.recording });
        else player.play({ kind: "tracks" }, [track.id]);
        return;
      }
      const best = offers[0]?.hit;
      if (best === null || best === undefined) {
        notices.say(`“${l.title}” wasn’t found on the streaming services.`);
        return;
      }
      const guess = await placed(best);
      if (still?.() === false) return;
      player.play({ kind: "tracks" }, [guess.id]);
      notices.say(`Playing the best guess: “${guess.title}” by ${guess.artist}.`, itIsRight(l.key, guess));
    } finally {
      looking = undefined;
    }
  }
</script>

<li class:dated={!byDay} oncontextmenu={(e) => { notices.attempt(choose(e)); }}>
  <button type="button" class="pic" tabindex="-1" aria-label="Play {l.title}" onclick={() => { if (t !== undefined) player.play({ kind: "tracks" }, [t.id]); else notices.attempt(find("play")); }}>
    <Cover url={t?.cover_url} name={t?.album ?? l.release ?? l.title} size={40} />
  </button>
  <span class="names">
    {#if t === undefined && (id === null || id === undefined)}
      <button type="button" class="title cut" disabled={looking !== undefined} title="Find this song" onclick={() => { notices.attempt(find("open")); }}>{looking === l.id ? "Looking for it…" : l.title}</button>
    {:else}
      <b class="cut"><To to={songTo(t?.recording ?? id)}>{l.title}</To></b>
    {/if}
    <small class="cut"><To to={artistTo(t?.artist_id)} artist={l.artist}>{l.artist}</To>{#if guessed(guess) && !standing.guest} <button type="button" class="doubt" title="This is the best guess. See what else it could be." aria-label="{l.title} is the best guess: see what else it could be" onclick={(e) => { chooseGuess(e, guess, l, async (x) => { await linkText(l.key, x.recording); }); }}>?</button>{/if}<span class="phone-only">{(l.release ?? t?.album) ? " · " : ""}<To to={albumTo(t?.album_id)}>{l.release ?? t?.album ?? ""}</To></span>{#if l.ended === "skipped"}<span title={heard(l)}> · skipped</span>{/if}</small>
  </span>
  <span class="soft cut album"><To to={albumTo(t?.album_id)}>{l.release ?? t?.album ?? ""}</To></span>
  <span class="from">{#if l.played_from}<Source streamed={l.played_from.streamed} then />{:else if t !== undefined}<Source streamed={t.streamed} also={t.also_streams} track={t.id} />{:else if l.page}<a class="soft" href={l.page} target="_blank" rel="noreferrer" title="Open where it was heard" aria-label="Open where {l.title} was heard"><Icon name="link" size={15} /></a>{:else if l.origin !== "played"}<small class="soft" title={ORIGINS[l.origin]}>{l.origin === "imported" ? "imp." : "ext."}</small>{/if}</span>
  <small class="figures soft length">{clock(t?.duration_ms)}</small>
  {#if undelivered(l) !== undefined}<span class="late" title={undelivered(l)} aria-label={undelivered(l)} role="img">!</span>{:else}<span></span>{/if}
  <time class="figures soft" datetime={at.toISOString()} title={[at.toLocaleString("en-GB"), heard(l)].filter((x) => x !== "").join("\n")}>{byDay ? at.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" }) : day(l.at)}</time>
  <button type="button" class="round" aria-label="More about {l.title}" onclick={(e) => { notices.attempt(choose(e)); }}><Icon name="more" /></button>
</li>

<style>
  li {
    display: grid;
    grid-template-columns: 44px minmax(0, 2fr) minmax(0, 1.4fr) 28px 44px 18px 48px 40px;
    gap: 14px;
    align-items: center;
    min-height: 56px;
    margin: 0 -10px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  .dated {
    grid-template-columns: 44px minmax(0, 2fr) minmax(0, 1.4fr) 28px 44px 18px 128px 40px;
  }
  .dated time {
    text-align: end;
    white-space: nowrap;
  }
  li:hover {
    background: var(--hover);
  }
  .pic {
    --cover-radius: 6px;
  }
  .names {
    display: grid;
    min-width: 0;
  }
  .names small {
    color: var(--ink-soft);
  }
  .title {
    max-width: 100%;
    font-weight: 700;
    text-align: start;
  }
  .title:hover {
    text-decoration: underline;
  }
  .from {
    display: grid;
    place-items: center;
  }
  .length {
    text-align: end;
  }
  .phone-only {
    display: none;
  }
  time {
    font-size: var(--size-small);
    text-align: end;
  }
  .late {
    font-weight: 700;
    text-align: center;
    color: var(--ink-soft);
  }
  .soft {
    color: var(--ink-soft);
  }
  .doubt {
    width: 18px;
    height: 18px;
    margin-inline-start: 4px;
    border-radius: 50%;
    background: var(--hover);
    font-weight: 700;
    color: var(--ink);
  }
  /* A phone: the album joins the artist's line; time, cover, names, source, menu. */
  @media (max-width: 720px) {
    li,
    .dated {
      grid-template-columns: 46px minmax(0, 1fr);
      grid-auto-flow: column;
      grid-auto-columns: auto;
      gap: 12px;
      min-height: 60px;
      padding-inline-end: 0;
    }
    .album,
    .length,
    .from,
    li > span:empty {
      display: none;
    }
    .phone-only {
      display: inline;
    }
  }
</style>
