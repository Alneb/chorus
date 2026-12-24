<script lang="ts">
  // For those who may correct the library: what needs a decision first, then the tools, one tab each.
  import { curation } from "../lib/curation.svelte";
  import { count } from "../lib/format";
  import { href, type TidyTab } from "../lib/router.svelte";
  import type { IconName } from "../lib/ui/icons";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Sections from "../lib/ui/Sections.svelte";
  import Changes from "../lib/ui/tidy/Changes.svelte";
  import Credits from "../lib/ui/tidy/Credits.svelte";
  import Questions from "../lib/ui/tidy/Questions.svelte";
  import Sources from "../lib/ui/tidy/Sources.svelte";
  import Spare from "../lib/ui/tidy/Spare.svelte";
  import Holes from "../lib/ui/tidy/Holes.svelte";
  import Lossy from "../lib/ui/tidy/Lossy.svelte";
  import ManyTags from "../lib/ui/tidy/ManyTags.svelte";
  import MoveFiles from "../lib/ui/tidy/MoveFiles.svelte";
  import WrittenTags from "../lib/ui/tidy/WrittenTags.svelte";
  const { tab, admin }: { tab: TidyTab; admin: boolean } = $props();
  const TABS: [TidyTab, string, IconName][] = [["todo", "To decide", "check"], ["changes", "Changes", "history"], ["missing", "Albums", "disc"], ["names", "Artist names", "person"], ["files", "Files", "folder"], ["sources", "Sources", "globe"]];
</script>

<PageHead title="Tidy up"><p class="soft">{curation.open === 0 ? "Nothing needs you right now." : `${count(curation.open, "question")} for you.`}</p></PageHead>
<Sections label="Tidy up" tabs={TABS.map(([t, name, icon]) => ({ to: href({ page: "tidy", tab: t }), name, icon, open: t === tab, ...(t === "todo" && curation.open > 0 ? { said: curation.open.toLocaleString() } : {}) }))}>
  {#if tab === "todo"}
    <section aria-label="Questions"><Questions /></section>
  {:else if tab === "changes"}
    <WrittenTags />
    <fieldset>
      <legend>Changes to the library</legend>
      <p>Everything chorus or a person changed, newest first. Each change can be taken back.</p>
      <Changes />
    </fieldset>
  {:else if tab === "missing"}
    <fieldset>
      <legend>Albums with songs missing</legend>
      <p>At least half of each is here as files. Those that lack least come first.</p>
      <Holes />
    </fieldset>
    <fieldset>
      <legend>Albums in lossy files only</legend>
      <p>Worth having again in better quality. Those you play most come first.</p>
      <Lossy />
    </fieldset>
    <fieldset>
      <legend>Files you no longer need</legend>
      <p>Lossy files of songs that are here in a lossless file too.</p>
      <Spare />
    </fieldset>
  {:else if tab === "names"}
    <fieldset>
      <legend>How a line of artists is read</legend>
      <p>“Simon &amp; Garfunkel” is one artist, “Burial + Four Tet” are two. A rule here decides the lines chorus can’t.</p>
      <Credits />
    </fieldset>
  {:else if tab === "files"}
    <fieldset>
      <legend>Tags of many songs</legend>
      <ManyTags />
    </fieldset>
    <WrittenTags />
    <fieldset>
      <legend>Where files belong</legend>
      <MoveFiles {admin} />
    </fieldset>
  {:else}
    <fieldset>
      <legend>Where names and facts come from</legend>
      <p>What each place chorus asks about the music (MusicBrainz, the catalogue…) has answered so far.</p>
      <Sources />
    </fieldset>
  {/if}
</Sections>

<style>
  .soft {
    color: var(--ink-soft);
  }
</style>
