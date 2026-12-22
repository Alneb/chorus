<script lang="ts">
  // For those who may correct the library: what needs a decision first, then the tools, one tab each.
  import { curation } from "../lib/curation.svelte";
  import { count } from "../lib/format";
  import { href, type TidyTab } from "../lib/router.svelte";
  import { openInSight } from "../lib/ui/tabs";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Changes from "../lib/ui/tidy/Changes.svelte";
  import Credits from "../lib/ui/tidy/Credits.svelte";
  import Questions from "../lib/ui/tidy/Questions.svelte";
  import Sources from "../lib/ui/tidy/Sources.svelte";
  import WrittenTags from "../lib/ui/tidy/WrittenTags.svelte";
  const { tab }: { tab: TidyTab } = $props();
  const TABS: [TidyTab, string][] = $derived([
    ["todo", curation.open > 0 ? `To decide (${curation.open.toLocaleString()})` : "To decide"],
    ["changes", "Changes"],
    ["names", "Artist names"],
    ["sources", "Sources"],
  ]);
</script>

<PageHead title="Tidy up"><p class="soft">{curation.open === 0 ? "Nothing needs you right now." : `${count(curation.open, "question")} for you.`}</p></PageHead>
<div class="settings">
  <nav class="tabs" aria-label="Tidy up" {@attach openInSight}>
    {#each TABS as [t, name] (t)}
      <a href={href({ page: "tidy", tab: t })} aria-current={t === tab ? "page" : undefined}>{name}</a>
    {/each}
  </nav>
  {#if tab === "todo"}
    <section aria-label="Questions"><Questions /></section>
  {:else if tab === "changes"}
    <p class="soft">Everything chorus or a person changed in the library, newest first. Each change can be taken back.</p>
    <WrittenTags />
    <Changes />
  {:else if tab === "names"}
    <p class="soft">How a line of artists is read: “Simon &amp; Garfunkel” is one artist, “Burial + Four Tet” are two. A rule here decides the lines chorus can’t.</p>
    <Credits />
  {:else}
    <p class="soft">What each place chorus asks about the music (MusicBrainz, the catalogue…) has answered so far.</p>
    <Sources />
  {/if}
</div>

<style>
  .soft {
    color: var(--ink-soft);
  }
</style>
