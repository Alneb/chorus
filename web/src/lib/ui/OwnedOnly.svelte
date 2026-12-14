<script lang="ts">
  // Shows only what is in the library, on every page that also lists what isn't.
  import { prefs } from "../prefs.svelte";
  import Icon from "./Icon.svelte";
</script>

<button type="button" class="quiet" aria-pressed={prefs.ownedOnly} onclick={() => { prefs.ownedOnly = !prefs.ownedOnly; }}><Icon name={prefs.ownedOnly ? "check" : "albums"} />{prefs.ownedOnly ? "Only yours" : "Yours and the rest"}</button>
