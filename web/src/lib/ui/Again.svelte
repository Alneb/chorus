<script lang="ts">
  // "Look again": reload a section that shows the server's live state.
  import { notices } from "../notices.svelte";
  const { load }: { load: () => Promise<void> } = $props();
</script>

<button type="button" class="quiet small" onclick={() => { notices.attempt(load()); }}>Look again</button>
