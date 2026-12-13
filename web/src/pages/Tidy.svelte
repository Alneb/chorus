<script lang="ts">
  // For those who may correct the library: open questions, what was changed, and rules.
  import { curation } from "../lib/curation.svelte";
  import { count } from "../lib/format";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Changes from "../lib/ui/tidy/Changes.svelte";
  import Credits from "../lib/ui/tidy/Credits.svelte";
  import Downloads from "../lib/ui/tidy/Downloads.svelte";
  import Questions from "../lib/ui/tidy/Questions.svelte";
  import Sources from "../lib/ui/tidy/Sources.svelte";
</script>

<PageHead title="Tidy up"><p class="soft">{curation.open === 0 ? "Nothing needs you right now." : count(curation.open, "open question")}</p></PageHead>
<div class="settings">
  <fieldset><legend>Questions</legend><Questions /></fieldset>
  <fieldset><legend>Downloads</legend><Downloads /></fieldset>
  <fieldset><legend>Changes</legend><Changes /></fieldset>
  <fieldset><legend>Who a line of artists names</legend><Credits /></fieldset>
  <fieldset><legend>Where facts come from</legend><Sources /></fieldset>
</div>

<style>
  .soft {
    color: var(--ink-soft);
  }
</style>
