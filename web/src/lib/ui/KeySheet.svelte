<script lang="ts">
  import { Dialog } from "bits-ui";
  import { KEYS, OTHERS, sheet } from "./keys.svelte";
  const groups = [["Playing", KEYS.map((k) => [k.shown, k.does] as const)] as const, ...OTHERS];
</script>

<Dialog.Root bind:open={sheet.open}>
  <Dialog.Portal>
    <Dialog.Overlay class="palette-behind" />
    <Dialog.Content class="key-sheet" aria-describedby={undefined}>
      <Dialog.Title level={2} class="ask-title">Keys</Dialog.Title>
      <div class="groups">
        {#each groups as [name, keys] (name)}
          <section>
            <h3>{name}</h3>
            <dl>{#each keys as [key, does] (key)}<div><dt>{does}</dt><dd><kbd>{key}</kbd></dd></div>{/each}</dl>
          </section>
        {/each}
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  :global(.key-sheet) {
    position: fixed;
    z-index: 41;
    top: 50%;
    left: 50%;
    overflow: auto;
    width: min(720px, calc(100vw - 24px));
    max-height: calc(100vh - 48px);
    padding: 24px;
    outline: none;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: var(--panel);
    translate: -50% -50%;
  }
  .groups {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(250px, 1fr));
    gap: 0 36px;
    margin-top: 16px;
  }
  section:first-child {
    grid-row: span 2;
  }
  h3 {
    margin: 0;
    padding-block: 10px 4px;
    font-size: var(--size-text);
    font-weight: 700;
  }
  dl div {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 34px;
  }
  dt {
    color: var(--ink-soft);
  }
  kbd {
    padding: 2px 8px;
    border: 1px solid var(--line);
    border-radius: 6px;
    font: 600 12px/1.4 var(--font-text);
  }
</style>
