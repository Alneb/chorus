<script lang="ts">
  // Downloads of one kind, an album's songs together. A row says what is usually asked; opening it says the rest:
  // when it was asked for and by whom, its tries, its file.
  import type { Snippet } from "svelte";
  import type { Schemas } from "../api/client";
  import { grouped } from "../downloadProgress";
  import { formatLabel, STATES } from "../downloads";
  import { ago, count, format, provider, size } from "../format";
  import { href } from "../router.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";

  type Row = Schemas["DownloadDto"];
  interface Props {
    rows: readonly Row[];
    /** The whole list: how many of an album's songs came. */
    all: readonly Row[];
    /** How often a song is tried. */
    tries: number;
    /** What can be done with one, or with an album's together. */
    acts?: Snippet<[Row[]]>;
  }
  const { rows, all, tries, acts }: Props = $props();
  const groups = $derived(grouped(rows, all));
  /** The rows and albums that are open. */
  let open: ReadonlySet<string> = $state.raw(new Set());
  function turn(key: string): void {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- replaced whole
    const next = new Set(open);
    if (!next.delete(key)) next.add(key);
    open = next;
  }

  const title = (d: Row): string => d.track?.title ?? "A song that is gone";
  const known = (d: Row): boolean => d.state === "done" && d.track !== null && d.track !== undefined && (d.track.streamed ?? null) === null;
  const clock = (at: number): string => new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const moment = (at: number): string => new Date(at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });

  function under(d: Row, inAlbum: boolean): string {
    const parts: (string | undefined)[] = inAlbum ? [] : [d.track?.artist, d.track?.album];
    parts.push(d.from === null || d.from === undefined ? undefined : provider(d.from));
    if (known(d) && d.track) parts.push(format(d.track));
    if (d.size !== null && d.size !== undefined) parts.push(size(d.size));
    if (d.state === "filed") parts.push(STATES.filed);
    if (d.state === "waiting" && (d.attempts ?? 0) > 0 && d.next_at) parts.push(`next try ${clock(d.next_at)}`);
    if ((d.state === "failed" || d.state === "done") && d.finished_at) parts.push(ago(d.finished_at));
    return parts.filter((x) => x !== undefined && x !== "").join(" · ");
  }

  function facts(d: Row): [string, string][] {
    const list: [string, string][] = [["Asked for", `${moment(d.asked_at)}${d.by ? ` by ${d.by}` : ""}`]];
    if (d.finished_at) list.push([d.state === "done" || d.state === "filed" ? "Came" : "Last try", moment(d.finished_at)]);
    if (d.state === "waiting" && d.next_at && d.next_at > Date.now()) list.push(["Next try", moment(d.next_at)]);
    if ((d.attempts ?? 0) > 0 && d.state !== "done") list.push(["Tries", `${String(d.attempts)} of ${String(tries)}`]);
    list.push(["Made as", formatLabel(d.format)]);
    if (known(d) && d.track) list.push(["Quality", format(d.track)]);
    if (d.path) list.push(["File", d.path]);
    if (d.reason) list.push(["The service said", d.reason]);
    return list;
  }
</script>

{#snippet more(key: string, name: string)}
  <button type="button" class="round more" aria-expanded={open.has(key)} aria-label="More about {name}" title={open.has(key) ? "Less" : "More"} onclick={() => { turn(key); }}><Icon name="forth" size={18} /></button>
{/snippet}

{#snippet row(d: Row, inAlbum: boolean)}
  <li class:bare={inAlbum}>
    {#if !inAlbum}<span class="pic"><Cover url={d.track?.cover_url} name={d.track?.album ?? title(d)} size={40} /></span>{/if}
    <span class="what">
      <a href={href({ page: "song", id: d.recording })}><b>{title(d)}</b></a>
      <small>{under(d, inAlbum)}</small>
      {#if d.trouble}<small class="reason">{d.trouble.says} {d.trouble.help}</small>{/if}
    </span>
    {#if acts !== undefined}<span class="acts">{@render acts([d])}</span>{/if}
    {@render more(d.recording, title(d))}
    {#if open.has(d.recording)}
      <dl>{#each facts(d) as [name, value] (name)}<dt>{name}</dt><dd>{value}</dd>{/each}</dl>
    {/if}
  </li>
{/snippet}

<ul>
  {#each groups as g (g.key)}
    {@const first = g.rows[0]}
    {#if g.rows.length === 1 && first !== undefined}
      {@render row(first, false)}
    {:else if first?.track}
      <li>
        <span class="pic"><Cover url={first.track.cover_url} name={first.track.album} size={40} /></span>
        <span class="what">
          <a href={href({ page: "album", id: first.track.album_id })}><b>{first.track.album}</b></a>
          <small>{[first.track.artist, count(g.rows.length, "song"), g.came === g.asked ? "" : `${String(g.came)} of ${String(g.asked)} came`].filter((x) => x !== "").join(" · ")}</small>
        </span>
        {#if acts !== undefined}<span class="acts">{@render acts(g.rows)}</span>{/if}
        {@render more(g.key, first.track.album)}
      </li>
      {#if open.has(g.key)}
        <li class="within"><ul>{#each g.rows as d (d.recording)}{@render row(d, true)}{/each}</ul></li>
      {/if}
    {/if}
  {/each}
</ul>

<style>
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  /* A cover is as wide as the box it is in. */
  .pic {
    flex: none;
    width: 40px;
    --cover-radius: 6px;
  }
  /* What can be done with a row, and the arrow that opens it, each keep their place. */
  ul > li {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr) auto 40px;
    gap: 4px 14px;
    align-items: center;
  }
  ul > .bare {
    grid-template-columns: minmax(0, 1fr) auto 40px;
  }
  .acts {
    display: flex;
    gap: 8px;
  }
  .what a:hover {
    text-decoration: underline;
  }
  .reason {
    color: var(--accent);
  }
  .more {
    grid-column: -2;
    color: var(--ink-soft);
    transform: rotate(90deg);
    transition: transform 0.15s ease;
  }
  .more[aria-expanded="true"] {
    transform: rotate(-90deg);
  }
  ul > .within {
    display: block;
    padding: 0 0 0 52px;
  }
  dl {
    display: grid;
    grid-column: 2 / -1;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 2px 14px;
    margin: 0 0 8px;
    font-size: var(--size-small);
  }
  dt {
    color: var(--ink-soft);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .bare dl {
    grid-column: 1 / -1;
  }
  @media (max-width: 720px) {
    ul > .within {
      padding-left: 16px;
    }
    ul > li {
      grid-template-columns: 40px minmax(0, 1fr) 40px;
    }
    ul > .bare {
      grid-template-columns: minmax(0, 1fr) 40px;
    }
    .more {
      grid-row: 1;
    }
    /* Under the names, not beside them. */
    .acts {
      grid-column: 2 / -1;
      grid-row: 2;
    }
    .bare .acts {
      grid-column: 1 / -1;
    }
    .acts:empty {
      display: none;
    }
  }
</style>
