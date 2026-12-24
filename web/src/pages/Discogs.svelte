<script lang="ts">
  // Discogs to walk through: an album, its editions, who made them, their other records. Asked now, never kept.
  import type { Schemas } from "../lib/api/client";
  import { discogsList, discogsPage, discogsSearch, messageOf } from "../lib/data";
  import { href, router } from "../lib/router.svelte";
  import Load from "../lib/ui/Load.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  /** `master/7`, or `search/Harbour Low Water`. */
  const { at }: { at: string } = $props();
  const looking = $derived(at.startsWith("search/") ? at.slice(7) : undefined);
  let words = $derived(looking ?? "");
  let more: Schemas["DiscogsRow"][] = $state.raw([]);
  /** Of the list: the next page's number, once more than the first was asked for. */
  let next: number | null | undefined = $state();
  let busy = $state(false);
  let wrong = $state("");
  const KINDS: Record<string, string> = { master: "Album", release: "Edition", artist: "Artist", label: "Label" };

  const rows = (page: number): Promise<Schemas["DiscogsList"]> => (looking === undefined ? discogsList(at, page) : discogsSearch(looking, page));
  async function further(page: number): Promise<void> {
    busy = true;
    wrong = "";
    try {
      const l = await rows(page);
      more = [...more, ...l.items];
      next = l.next ?? null;
    } catch (e) {
      wrong = messageOf(e);
    }
    busy = false;
  }
  function look(e: SubmitEvent): void {
    e.preventDefault();
    if (words.trim() !== "") router.go({ page: "discogs", at: `search/${words.trim()}` });
  }
</script>

{#snippet value(v: Schemas["DiscogsRef"])}
  {#if v.at === null || v.at === undefined}{v.name}{:else}<a href={href({ page: "discogs", at: v.at })}>{v.name}</a>{/if}{#if v.note !== null && v.note !== undefined}&nbsp;<small>{v.note}</small>{/if}
{/snippet}
{#snippet facts(all: Schemas["DiscogsFact"][])}
  <dl>
    {#each all as f (f.what)}
      <dt>{f.what}</dt><dd>{#each f.values as v, i (i)}{i > 0 ? ", " : ""}{@render value(v)}{/each}</dd>
    {/each}
  </dl>
{/snippet}
{#snippet list(name: string)}
  <Load load={() => rows(1)} waiting="Asking Discogs…">
    {#snippet children(l)}
      {@const all = [...l.items, ...more]}
      {@const then = next === undefined ? l.next : next}
      <section>
        <h2>{name}</h2>
        {#if all.length === 0}<p class="soft">Discogs has nothing by these words.</p>{/if}
        <ul>
          {#each all as r, i (i)}
            <li><a href={href({ page: "discogs", at: r.at })}><span>{r.title}</span><small>{looking === undefined ? r.note : [KINDS[r.at.split("/")[0] ?? ""] ?? "", r.note].filter((x) => x !== "").join(" · ")}</small></a></li>
          {/each}
        </ul>
        {#if then !== null && then !== undefined}<button type="button" class="quiet" disabled={busy} onclick={() => { void further(then); }}>{busy ? "Asking…" : "Show more"}</button>{/if}
        {#if wrong !== ""}<p role="alert">{wrong}</p>{/if}
      </section>
    {/snippet}
  </Load>
{/snippet}

{#if looking === undefined}
  <Load load={() => discogsPage(at)} waiting="Asking Discogs…">
    {#snippet children(p)}
      <PageHead title={p.title}>
        {#if p.by.length > 0}<p>{#each p.by as v, i (i)}{i > 0 ? ", " : ""}<b>{@render value(v)}</b>{/each}</p>{/if}
        <p class="soft">{KINDS[p.at.split("/")[0] ?? ""] ?? ""} at Discogs</p>
      </PageHead>
      {#if p.facts.length > 0}<section>{@render facts(p.facts)}</section>{/if}
      {#if p.text !== null && p.text !== undefined}<section><h2>Notes</h2><p class="text">{p.text}</p></section>{/if}
      {#if p.tracks.length > 0}
        <section>
          <h2>Songs</h2>
          <ol>
            {#each p.tracks as t, i (i)}
              <li class:heading={t.heading}>
                <span class="soft">{t.position}</span>
                <span>{t.title}{#each t.credits as c (c.what)}<small>{c.what} {#each c.values as v, n (n)}{n > 0 ? ", " : ""}{@render value(v)}{/each}</small>{/each}</span>
                <span class="soft">{t.length ?? ""}</span>
              </li>
            {/each}
          </ol>
        </section>
      {/if}
      {#if p.credits.length > 0}<section><h2>Credits</h2>{@render facts(p.credits)}</section>{/if}
      {#if p.list !== null && p.list !== undefined}{@render list(p.list)}{/if}
    {/snippet}
  </Load>
{:else}
  <PageHead title="Discogs"><p class="soft">Records, artists and labels in Discogs’ database.</p></PageHead>
  <form onsubmit={look}><input class="field" type="search" aria-label="Search Discogs" placeholder="An album, an artist, a label" bind:value={words} /><button type="submit" class="quiet">Search</button></form>
  {#if looking.trim() !== ""}{@render list("Found")}{/if}
{/if}
<p class="foot">
  <small>{#if looking === undefined}<a href={href({ page: "discogs", at: "search/" })}>Search Discogs</a> · {/if}Data provided by <a href={looking === undefined ? `https://www.discogs.com/${at}` : "https://www.discogs.com/"} target="_blank" rel="noreferrer">Discogs</a>. This application uses Discogs’ API but is not affiliated with, sponsored or endorsed by Discogs. “Discogs” is a trademark of Zink Media, LLC.</small>
</p>

<style>
  section,
  form,
  .foot {
    padding: 10px 28px 14px;
  }
  form {
    display: flex;
    gap: 10px;
  }
  input {
    flex: 1;
    max-width: 44ch;
  }
  .soft,
  .foot,
  small {
    color: var(--ink-soft);
  }
  dl {
    display: grid;
    grid-template-columns: minmax(8ch, auto) 1fr;
    gap: 7px 22px;
    margin: 8px 0;
  }
  dt {
    max-width: 22ch;
    color: var(--ink-soft);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .text {
    max-width: 78ch;
    margin-top: 8px;
    line-height: 1.6;
    white-space: pre-line;
    overflow-wrap: anywhere;
    user-select: text;
  }
  ol,
  ul {
    margin: 8px 0;
    padding: 0;
    list-style: none;
  }
  ol li {
    display: grid;
    grid-template-columns: 5ch 1fr auto;
    gap: 14px;
    padding: 6px 0;
  }
  .heading {
    margin-top: 8px;
    font-weight: 600;
  }
  ol small {
    display: block;
  }
  ul a {
    display: grid;
    gap: 2px;
    min-height: 44px;
    padding: 6px 0;
  }
  dd a:hover,
  p a:hover,
  ul a:hover span {
    text-decoration: underline;
  }
  @media (max-width: 720px) {
    section,
    form,
    .foot {
      padding-inline: 18px;
    }
  }
</style>
