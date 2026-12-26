<script lang="ts">
  // What the radio has learned from the plays, and the ways to change it (docs/design/RADIO.md): artists and genres
  // it plays more or less, and what is never played unasked, each with its way back.
  import { api, type Schemas } from "../lib/api/client";
  import { changes } from "../lib/changes.svelte";
  import { must, mustBeDone } from "../lib/data";
  import { marks } from "../lib/marks.svelte";
  import { notices } from "../lib/notices.svelte";
  import { href } from "../lib/router.svelte";
  import Cover from "../lib/ui/Cover.svelte";
  import HistoryHead from "../lib/ui/HistoryHead.svelte";
  import Icon from "../lib/ui/Icon.svelte";
  import Load from "../lib/ui/Load.svelte";
  import To from "../lib/ui/To.svelte";
  type Taste = Schemas["TasteDto"];
  type Hidden = Schemas["HiddenDto"];

  /** Rows shown before "Show all". */
  const FEW = 12;

  let taste: Taste | undefined = $state.raw();
  let every: readonly string[] = $state([]);
  const read = async (): Promise<void> => { taste = must(await api.GET("/api/taste")); };

  const more = $derived((taste?.artists ?? []).filter((a) => a.say > 0 || (a.say === 0 && a.lean > 0)));
  const less = $derived((taste?.artists ?? []).filter((a) => a.say < 0 || (a.say === 0 && a.lean <= 0)).toReversed());

  async function sayArtist(id: Schemas["ArtistUid"], say: number): Promise<void> {
    mustBeDone(await api.PUT("/api/taste/artists/{id}", { params: { path: { id } }, body: { say } }));
    await read();
  }
  async function forget(id: Schemas["ArtistUid"], name: string): Promise<void> {
    mustBeDone(await api.DELETE("/api/taste/artists/{id}", { params: { path: { id } } }));
    notices.say(`Starting again with ${name}. The plays stay in your history.`);
    await read();
  }
  async function sayGenre(genre: string, say: number): Promise<void> {
    mustBeDone(await api.PUT("/api/taste/genres", { body: { genre, say } }));
    await read();
  }
  async function bringBack(h: Hidden): Promise<void> {
    if (h.kind === "artist") {
      const who = { kind: "artist", id: h.id } as const;
      marks.refuse(who, false);
      await marks.told(who);
    } else {
      const song = { kind: "recording", id: h.id } as const;
      marks.hide(song, false);
      await marks.told(song);
    }
    await read();
  }

  const plays = (heard: number, skipped: number): string =>
    [heard > 0 ? `${heard.toLocaleString()} heard` : "", skipped > 0 ? `${skipped.toLocaleString()} skipped` : ""].filter((x) => x !== "").join(" · ");
  const asked = (say: number): string => (say > 0 ? "You asked for more" : say < 0 ? "You asked for less" : "");
</script>

{#snippet choice(say: number, name: string, set: (to: number) => void)}
  <span class="say" role="group" aria-label="How much of {name}">
    <button type="button" class="round" aria-pressed={say < 0} aria-label="Less of {name}" title={say < 0 ? "Go by my plays again" : "Less"} onclick={() => { set(say < 0 ? 0 : -1); }}><Icon name="less" size={20} /></button>
    <button type="button" class="round" aria-pressed={say > 0} aria-label="More of {name}" title={say > 0 ? "Go by my plays again" : "More"} onclick={() => { set(say > 0 ? 0 : 1); }}><Icon name="plus" size={20} /></button>
  </span>
{/snippet}

{#snippet told(say: number, heard: number, skipped: number, a?: Taste["artists"][number])}
  {#if heard + skipped > 0}<span class="bar" aria-hidden="true"><i style:width="{(heard / (heard + skipped)) * 100}%"></i></span>{/if}
  <small>
    {#if heard + skipped === 0}{asked(say)}
    {:else if a !== undefined}
      {#if heard > 0}<a href={href({ page: "history", find: `"${a.name.replaceAll('"', "")}"` })} title="See these plays">{plays(heard, skipped)}</a>{:else}{plays(heard, skipped)}{/if}
      · <button type="button" class="forget" aria-label="Forget what was heard of {a.name}" title="What was heard so far no longer counts" onclick={() => { notices.attempt(forget(a.id, a.name)); }}>Forget</button>
    {:else}{plays(heard, skipped)}{/if}
  </small>
{/snippet}

{#snippet artists(title: string, about: string, list: Taste["artists"])}
  {#if list.length > 0}
    <section>
      <h2>{title} <small>{list.length}</small></h2>
      <p>{about}</p>
      <ul>
        {#each every.includes(title) ? list : list.slice(0, FEW) as a (a.id)}
          <li>
            <Cover url={a.picture_url} name={a.name} size={56} round />
            <span class="names">
              <To to={{ page: "artist", id: a.id }} cut>{a.name}</To>
              {@render told(a.say, a.heard, a.skipped, a)}
            </span>
            {@render choice(a.say, a.name, (to) => { notices.attempt(sayArtist(a.id, to)); })}
          </li>
        {/each}
      </ul>
      {#if !every.includes(title) && list.length > FEW}<button type="button" class="quiet all" onclick={() => { every = [...every, title]; }}>Show all {list.length}</button>{/if}
    </section>
  {/if}
{/snippet}

<HistoryHead page="learned" />
<Load waiting="Loading…" on={changes.history} load={read}>
  {#if taste !== undefined}
    <div class="page">
      <p class="about">What you hear to the end brings more of the same, what you skip brings less. Press + or − to decide it yourself.</p>
      {@render artists("More of these", "Suggestions and radios lean towards them.", more)}
      {@render artists("Less of these", "They still come up, only less often.", less)}
      {#if taste.genres.length > 0}
        <section>
          <h2>Genres <small>{taste.genres.length}</small></h2>
          <p>In the radio that plays now, and those you set.</p>
          <ul>
            {#each taste.genres as g (g.name)}
              <li class="plain">
                <span class="names"><b class="cut">{g.name}</b>{@render told(g.say, g.heard, g.skipped)}</span>
                {@render choice(g.say, g.name, (to) => { notices.attempt(sayGenre(g.name, to)); })}
              </li>
            {/each}
          </ul>
        </section>
      {/if}
      {#if taste.hidden.length > 0}
        <section>
          <h2>Never played unasked <small>{taste.hidden.length}</small></h2>
          <p>You hid these. They play only when you pick them.</p>
          <ul>
            {#each taste.hidden as h (`${h.kind}:${h.id}`)}
              <li class="plain">
                {#if h.kind === "artist"}<span class="names"><To to={{ page: "artist", id: h.id }} cut>{h.name}</To><small>Artist</small></span>
                {:else}<span class="names"><To to={{ page: "song", id: h.id }} cut>{h.title}</To><small class="cut">{h.artist}</small></span>{/if}
                <button type="button" class="quiet small" onclick={() => { notices.attempt(bringBack(h)); }}>Bring back</button>
              </li>
            {/each}
          </ul>
        </section>
      {/if}
      {#if taste.artists.length === 0 && taste.hidden.length === 0 && taste.genres.length === 0}
        <p><small>Nothing yet. Listen for a while and it shows up here.</small></p>
      {/if}
    </div>
  {/if}
</Load>

<style>
  .page {
    display: grid;
    gap: 34px;
    padding: 4px var(--side) 28px;
  }
  .about {
    max-width: 62ch;
    margin: 0;
    color: var(--ink-soft);
  }
  h2,
  section > p {
    margin: 0;
  }
  h2 small,
  section > p,
  small {
    color: var(--ink-soft);
  }
  h2 small {
    font-weight: 400;
  }
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 330px), 1fr));
    gap: 10px;
    margin: 12px 0 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr) auto;
    gap: 14px;
    align-items: center;
    padding: 12px 12px 12px 14px;
    border-radius: 14px;
    background: var(--hover);
  }
  .plain {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  .names {
    display: grid;
    gap: 3px;
    min-width: 0;
  }
  .names > :first-child {
    font-weight: 600;
  }
  /* How much of it was heard, the rest skipped. */
  .bar {
    width: min(100%, 170px);
    height: 4px;
    margin: 3px 0 1px;
    overflow: hidden;
    border-radius: 2px;
    background: color-mix(in oklab, var(--ink) 22%, transparent);
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .forget {
    color: inherit;
    font: inherit;
  }
  .forget:hover {
    text-decoration: underline;
    color: var(--ink);
  }
  .say {
    display: flex;
    gap: 6px;
  }
  .say .round {
    background: var(--panel);
  }
  .say [aria-pressed="true"] {
    background: var(--fill);
    color: var(--on-fill);
  }
  .all {
    margin-top: 12px;
  }
</style>
