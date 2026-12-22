<script lang="ts">
  // Shows only what is in the library, on every page that also lists what isn't.
  import { prefs } from "../prefs.svelte";
  import { standing } from "../standing.svelte";
  import Icon from "./Icon.svelte";
</script>

{#if !standing.guest}<button type="button" class="quiet" aria-pressed={prefs.ownedOnly} aria-label="Only yours" title={prefs.ownedOnly ? "Only yours" : "Yours and the rest"} onclick={() => { prefs.ownedOnly = !prefs.ownedOnly; }}><Icon name={prefs.ownedOnly ? "check" : "albums"} /><span class="word">{prefs.ownedOnly ? "Only yours" : "Yours and the rest"}</span></button>{/if}
