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
  import Load from "../lib/ui/Load.svelte";
  import To from "../lib/ui/To.svelte";
  type Taste = Schemas["TasteDto"];
  type Hidden = Schemas["HiddenDto"];

  const SAYS = [[-1, "Less"], [0, "By my plays"], [1, "More"]] as const;
  /** Rows shown before "Show all". */
  const FEW = 12;

  let taste: Taste | undefined = $state.raw();
  let every = $state(false);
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
    [heard > 0 ? `${String(heard)} heard` : "", skipped > 0 ? `${String(skipped)} skipped` : ""].filter((x) => x !== "").join(", ") || "Set by you";
</script>

{#snippet choice(say: number, name: string, set: (to: number) => void)}
  <div class="segments" role="group" aria-label="How much of {name}">
    {#each SAYS as [value, label] (value)}<button type="button" aria-pressed={say === value} onclick={() => { set(value); }}>{label}</button>{/each}
  </div>
{/snippet}

{#snippet artists(title: string, list: Taste["artists"])}
  {#if list.length > 0}
    <section>
      <h2>{title}</h2>
      <ul>
        {#each every ? list : list.slice(0, FEW) as a (a.id)}
          <li>
            <Cover url={a.picture_url} name={a.name} size={40} round />
            <span class="names"><To to={{ page: "artist", id: a.id }} artist={a.name} cut>{a.name}</To><small>{#if a.heard > 0}<a href={href({ page: "history", find: `"${a.name.replaceAll('"', "")}"` })} title="See these plays">{plays(a.heard, a.skipped)}</a>{:else}{plays(a.heard, a.skipped)}{/if}</small></span>
            {@render choice(a.say, a.name, (to) => { notices.attempt(sayArtist(a.id, to)); })}
            <button type="button" class="quiet small" title="What was heard so far no longer counts" onclick={() => { notices.attempt(forget(a.id, a.name)); }}>Forget</button>
          </li>
        {/each}
      </ul>
      {#if !every && list.length > FEW}<button type="button" class="quiet" onclick={() => { every = true; }}>Show all {list.length}</button>{/if}
    </section>
  {/if}
{/snippet}

<HistoryHead page="learned" />
<Load waiting="Loading…" on={changes.history} load={read}>
  {#if taste !== undefined}
    <div class="page">
      <p class="about">Songs you hear to the end bring more of the same to a radio, skipped ones a little less. Nothing is ever hidden unless you say so.</p>
      {#if taste.hidden.length > 0}
        <section>
          <h2>Never played unasked</h2>
          <ul>
            {#each taste.hidden as h (`${h.kind}:${h.id}`)}
              <li class="plain">
                {#if h.kind === "artist"}<span class="names"><To to={{ page: "artist", id: h.id }} artist={h.name} cut>{h.name}</To><small>Artist</small></span>
                {:else}<span class="names"><To to={{ page: "song", id: h.id }} cut>{h.title}</To><small class="cut">{h.artist}</small></span>{/if}
                <button type="button" class="quiet small" onclick={() => { notices.attempt(bringBack(h)); }}>Bring back</button>
              </li>
            {/each}
          </ul>
        </section>
      {/if}
      {@render artists("More of these", more)}
      {@render artists("Less of these", less)}
      {#if taste.genres.length > 0}
        <section>
          <h2>Genres</h2>
          <ul>
            {#each taste.genres as g (g.name)}
              <li class="plain">
                <span class="names"><b class="cut">{g.name}</b><small>{g.say === 0 ? `${plays(g.heard, g.skipped)} in this radio` : "Set by you"}</small></span>
                {@render choice(g.say, g.name, (to) => { notices.attempt(sayGenre(g.name, to)); })}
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
    gap: 26px;
    padding: 4px 28px 28px;
  }
  .about {
    max-width: 62ch;
    margin: 0;
    color: var(--ink-soft);
  }
  h2 {
    margin-bottom: 6px;
  }
  li {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr) auto auto;
    gap: 8px 14px;
    align-items: center;
    min-height: 60px;
    border-bottom: 1px solid var(--line);
  }
  .plain {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  .names {
    display: grid;
    min-width: 0;
  }
  .names > :first-child {
    font-weight: 600;
  }
  small {
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    .page {
      padding-inline: 18px;
    }
    /* The choice under the name, over the whole width. */
    li:not(.plain) {
      grid-template-columns: 40px minmax(0, 1fr) auto;
      padding-block: 8px;
    }
    li:has(.segments) .segments {
      grid-column: 1 / -1;
      grid-row: 2;
    }
  }
</style>
