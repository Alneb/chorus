<script lang="ts">
  import { api, type Schemas } from "../lib/api/client";
  import { must, playingNow, recentListens, recording } from "../lib/data";
  import { count } from "../lib/format";
  import { placed } from "../lib/found";
  import { days, identify } from "../lib/listening";
  import { changes } from "../lib/changes.svelte";
  import { notices } from "../lib/notices.svelte";
  import { player } from "../lib/player";
  import Load from "../lib/ui/Load.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import { ask } from "../lib/ui/ask.svelte";
  import { menu } from "../lib/ui/menu.svelte";
  import { href, router } from "../lib/router.svelte";
  type Listen = Schemas["ListenDto"];

  const services = { listenbrainz: "ListenBrainz", lastfm: "Last.fm" } as const;

  /** Where a listen was not delivered yet, and why; nothing when every service has it. */
  function undelivered(l: Listen): string | undefined {
    const late = (l.deliveries ?? []).filter((d) => d.state !== "sent");
    const says = { pending: "waits to be sent", held: "is held until you sign in again", failed: "refused it", sent: "has it" } as const;
    return late.length === 0 ? undefined : late.map((d) => `${services[d.service]} ${says[d.state]}${d.reason ? ` (${d.reason})` : ""}`).join("; ");
  }

  let older: Listen[] = $state.raw([]);
  let end = $state(false);

  async function more(before: number): Promise<void> {
    const next = must(await api.GET("/api/listens", { params: { query: { before, limit: 200 } } }));
    older = [...older, ...next];
    end = next.length === 0;
  }

  async function remove(l: Listen): Promise<void> {
    const text = `“${l.title}” goes from your history, and from the scrobbling services that allow it.`;
    if (!(await ask.sure({ title: "Delete this listen?", text, action: "Delete" }))) return;
    const done = must(await api.DELETE("/api/listens/{id}", { params: { path: { id: l.id } } }));
    older = older.filter((x) => x.id !== l.id);
    changes.saw("history");
    if (done.kept_at.length > 0) notices.say("Last.fm can't delete it: take it out there by hand.");
  }

  function choose(e: MouseEvent, l: Listen): void {
    const song = l.recording;
    menu.open(e, [
      ...(song === null || song === undefined
        ? [{ label: "Play", act: () => { notices.attempt(find(l, "play")); } }, { label: "Say which song it is…", act: () => { router.go({ page: "links" }); } }]
        : [{ label: "Play", act: () => { notices.attempt(play(song)); } }, { label: "About this song", act: () => { router.go({ page: "song", id: song }); } }]),
      { label: "Delete this listen…", act: () => { notices.attempt(remove(l)); } },
    ]);
  }

  async function play(id: Schemas["RecordingUid"]): Promise<void> {
    const track = (await recording(id)).appearances[0]?.track;
    if (track === undefined) notices.say("That song can’t be played any more.");
    else player.play({ kind: "tracks" }, [track]);
  }

  let looking: string | undefined = $state();

  /** A listen known by name only: find its song, then do what a known one does. */
  async function find(l: Listen, then: "open" | "play"): Promise<void> {
    looking = l.id;
    try {
      const { track, offers } = await identify(l.key);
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
      player.play({ kind: "tracks" }, [guess.id]);
      notices.say(`Playing the best guess: “${guess.title}” by ${guess.artist}.`, { label: "It’s right", act: async () => { must(await api.PUT("/api/listens/links/{key}", { params: { path: { key: l.key } }, body: { recording: guess.recording } })); changes.saw("history"); } });
    } finally {
      looking = undefined;
    }
  }
</script>

<HistoryHead page="history" />
<Load on={changes.history} load={playingNow}>
  {#snippet meanwhile()}{/snippet}
  {#snippet children({ playing })}
    {#if playing}
      <p class="now"><Icon name="play" /> <span class="cut"><b>{playing.title}</b> <span class="soft">{playing.artist}{playing.device ? ` · on ${playing.device}` : ""}</span></span></p>
    {/if}
  {/snippet}
</Load>
<Load on={changes.history} load={recentListens}>
  {#snippet children(newest)}
    {@const all = [...newest, ...older]}
    {#each days(all) as [name, listens] (name)}
      <section>
        <h2>{name} <small>{count(listens.length, "song")}</small></h2>
        <ol>
          {#each listens as l (l.id)}
            {@const id = l.recording}
            <li>
              <small class="figures">{new Date(l.at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}</small>
              {#if id === null || id === undefined}
                <button type="button" class="cut" disabled={looking !== undefined} onclick={() => { notices.attempt(find(l, "open")); }}>{looking === l.id ? "Looking for it…" : l.title}</button>
              {:else}
                <a class="cut" href={href({ page: "song", id })}>{l.title}</a>
              {/if}
              <span class="soft cut">{l.artist}</span>
              <span class="soft cut album">{l.release ?? ""}</span>
              {#if undelivered(l) !== undefined}<span class="late" title={undelivered(l)} aria-label={undelivered(l)} role="img">!</span>{:else}<span></span>{/if}
              <button type="button" class="round" aria-label="More about {l.title}" onclick={(e) => { choose(e, l); }}><Icon name="more" /></button>
            </li>
          {/each}
        </ol>
      </section>
    {:else}
      <p>Songs you play show up here.</p>
    {/each}
    {@const last = all.at(-1)}
    {#if last !== undefined && !end}
      <p><button type="button" class="quiet" onclick={() => { notices.attempt(more(last.at)); }}>Show older</button></p>
    {/if}
  {/snippet}
</Load>

<style>
  section,
  p {
    padding: 8px 28px 18px;
  }
  li {
    display: grid;
    grid-template-columns: 52px minmax(0, 2fr) minmax(0, 1.4fr) minmax(0, 1.4fr) 18px 40px;
    gap: 14px;
    align-items: center;
    min-height: 38px;
    margin: 0 -10px;
    padding: 0 10px;
    border-radius: var(--radius-control);
  }
  li:hover {
    background: var(--hover);
  }
  li > .cut:is(a, button) {
    max-width: 100%;
    font-weight: 700;
  }
  li > .cut:is(a, button):hover {
    text-decoration: underline;
  }
  .now {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .late {
    font-weight: 700;
    text-align: center;
    color: var(--ink-soft);
  }
  .soft {
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    section,
    p {
      padding-inline: 18px;
    }
    li {
      grid-template-columns: 46px 1fr 1fr 18px 40px;
    }
    .album {
      display: none;
    }
  }
</style>
