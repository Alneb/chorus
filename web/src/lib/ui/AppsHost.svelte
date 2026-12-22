<script lang="ts">
  // What plays in one's other apps, opened from "Play on" (Shell draws it).
  import { Dialog } from "bits-ui";
  import { apps } from "../apps.svelte";
  import AppPlays from "./AppPlays.svelte";
</script>

<Dialog.Root bind:open={apps.open}>
  <Dialog.Portal>
    <Dialog.Overlay class="palette-behind" />
    <Dialog.Content class="ask-dialog" aria-describedby={undefined}>
      <div class="in">
        <Dialog.Title level={2} class="ask-title">In your other apps</Dialog.Title>
        {#each apps.list as app (app.device)}<AppPlays {app} />{/each}
        <button type="button" class="quiet" onclick={() => { apps.open = false; }}>Close</button>
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  .in {
    display: grid;
    gap: 16px;
    padding: 24px;
  }
  .quiet {
    justify-self: end;
    padding-inline: 20px;
  }
</style>
