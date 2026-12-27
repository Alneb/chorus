<script lang="ts">
  import { Dialog } from "bits-ui";
  import { ask } from "./ask.svelte";

  const q = $derived(ask.question);
  let typed = $derived(q?.name ?? "");
  const ready = $derived(q?.name === undefined || typed.trim() !== "");

  function go(e: SubmitEvent): void {
    e.preventDefault();
    if (ready) ask.answer(typed.trim());
  }
</script>

<Dialog.Root bind:open={() => q !== undefined, (open) => { if (!open) ask.answer(undefined); }}>
  <Dialog.Portal>
    <Dialog.Overlay class="palette-behind" />
    <Dialog.Content class="ask-dialog" aria-describedby={undefined}>
      {#if q !== undefined}
        <form onsubmit={go}>
          <Dialog.Title level={2} class="ask-title">{q.title}</Dialog.Title>
          {#if q.text !== undefined}<p>{q.text}</p>{/if}
          {#if q.long === true}
            <textarea aria-label={q.what ?? "Name"} bind:value={typed} maxlength="2000" rows="6" onfocus={(e) => { e.currentTarget.setSelectionRange(typed.length, typed.length); }}></textarea>
          {:else if q.name !== undefined}
            <input aria-label={q.what ?? "Name"} bind:value={typed} maxlength="200" autocomplete="off" onfocus={(e) => { e.currentTarget.select(); }} />
          {/if}
          <div class="acts">
            <button type="button" class="quiet" onclick={() => { ask.answer(undefined); }}>Cancel</button>
            <button type="submit" class="go" disabled={!ready}>{q.action}</button>
          </div>
        </form>
      {/if}
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  :global(.ask-dialog) {
    position: fixed;
    z-index: 41;
    top: 24vh;
    left: 50%;
    width: min(420px, calc(100vw - 24px));
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: var(--panel);
    translate: -50% 0;
  }
  form {
    display: grid;
    gap: 16px;
    padding: 24px;
  }
  :global(.ask-title) {
    font: var(--weight-title) 25px/1.15 var(--font-title);
    letter-spacing: -0.02em;
  }
  p {
    color: var(--ink-soft);
    white-space: pre-line;
  }
  input {
    height: 46px;
    padding: 0 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--hover);
    font-size: 16px;
  }
  textarea {
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: var(--radius-control);
    background: var(--hover);
    font-size: 16px;
    line-height: 1.5;
    resize: vertical;
  }
  .acts {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
  }
  .acts button {
    padding-inline: 20px;
  }
</style>
