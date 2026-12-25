<script lang="ts">
  // Albums that music magazines praise, and which magazines: nothing is read until somebody chooses one.
  import type { Schemas } from "../api/client";
  import type { FoundCard } from "../found";
  import { notices } from "../notices.svelte";
  import FoundCards from "./FoundCards.svelte";
  import Icon from "./Icon.svelte";

  type Reviewer = Schemas["ReviewerDto"];
  interface Props {
    albums: readonly Schemas["SuggestedAlbumDto"][];
    card: (a: Schemas["SuggestedAlbumDto"]) => FoundCard;
    reviewers: readonly Reviewer[];
    choose: (ids: Reviewer["id"][]) => Promise<void>;
  }
  const { albums, card, reviewers, choose }: Props = $props();
  const mine = $derived(reviewers.filter((r) => r.chosen));
  const silent = $derived(mine.filter((r) => r.trouble !== undefined && r.trouble !== null));
  const cards = $derived(albums.map((a): FoundCard => ({ ...card(a), note: [a.artist, ...(a.praise ?? []).map((p) => p.by), ...why(a)].join(" · ") })));
  function why({ fits }: Schemas["SuggestedAlbumDto"]): string[] {
    if (fits?.kind === "artist") return ["you play them"];
    if (fits?.kind === "near") return [`near ${fits.name}`];
    return fits?.kind === "genre" ? [fits.name] : [];
  }
  /** Why there is nothing, when it isn't a magazine's silence. */
  const none = $derived.by(() => {
    if (albums.length > 0) return "";
    if (mine.length === 0) return "Choose music magazines you trust, and the albums they praise that fit what you play appear here.";
    if (mine.some((r) => !r.asked)) return "Chorus is reading their reviews. The albums appear here in some minutes.";
    return silent.length === mine.length ? "" : "They praised nothing these two months that fits what you play and isn’t here already.";
  });

  function turn(box: HTMLInputElement, r: Reviewer): void {
    const on = box.checked;
    notices.save(box, !on, choose(reviewers.filter((x) => (x.id === r.id ? on : x.chosen)).map((x) => x.id)));
  }
</script>

{#if reviewers.length > 0}
  <section aria-label="Praised by magazines">
    {#if cards.length > 0}
      <FoundCards title="Praised by magazines" note="from those you chose, what fits what you play" {cards} row>
        {#snippet corner(i)}
          {@const a = albums[i]}
          {@const first = a?.praise?.[0]}
          {#if a !== undefined && first !== undefined}
            <a class="round corner" href={first.url} target="_blank" rel="noreferrer" aria-label="What {first.by} says of {a.title}" title="Read what {first.by} says"><Icon name="link" size={15} /></a>
          {/if}
        {/snippet}
      </FoundCards>
    {:else}
      <h2>Praised by magazines</h2>
    {/if}
    {#if none !== ""}<p>{none}</p>{/if}
    {#each silent as r (r.id)}<p>{r.trouble}. Chorus asks again within two hours.</p>{/each}
    <details open={mine.length === 0}>
      <summary>Which magazines</summary>
      <ul>
        {#each reviewers as r (r.id)}
          <li><label><input type="checkbox" checked={r.chosen} onchange={(e) => { turn(e.currentTarget, r); }} /><span>{r.name}<small>{r.about}</small></span></label></li>
        {/each}
      </ul>
    </details>
  </section>
{/if}

<style>
  h2 {
    padding: 14px 28px 8px;
  }
  p,
  details {
    padding: 0 28px 10px;
    color: var(--ink-soft);
  }
  summary {
    width: fit-content;
    cursor: pointer;
  }
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
    gap: 4px 18px;
    margin-top: 8px;
    color: var(--ink);
  }
  label {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 44px;
  }
  label small {
    display: block;
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    h2,
    p,
    details {
      padding-inline: 18px;
    }
  }
</style>
