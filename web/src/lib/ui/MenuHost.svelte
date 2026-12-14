<script lang="ts">
  // The one menu. Bits UI gives it its keys, its place on the screen and its meaning to screen readers.
  import { DropdownMenu } from "bits-ui";
  import Icon from "./Icon.svelte";
  import { menu } from "./menu.svelte";

  /** Once this menu has closed: what it does may open the next one. */
  const after = (act: () => void) => (): void => { setTimeout(act); };
  const anchor = { getBoundingClientRect: () => menu.at };
</script>

<DropdownMenu.Root bind:open={() => menu.items.length > 0, (open) => { if (!open) menu.close(); }}>
  <DropdownMenu.Portal>
    <DropdownMenu.Content
      customAnchor={anchor}
      align="start"
      sideOffset={4}
      collisionPadding={8}
      preventScroll={false}
      onCloseAutoFocus={(e) => { e.preventDefault(); menu.refocus(); }}
    >
      {#snippet child({ wrapperProps, props, open })}
        {#if open}
          <div {...wrapperProps}>
            <div {...props} class="menu">
              {#each menu.items as item, i (i)}
                {#if item.split === true}<DropdownMenu.Separator class="split" />{/if}
                <DropdownMenu.Item onSelect={after(item.act)} textValue={item.label}>
                  {#snippet child({ props: row })}
                    <div {...row} class="item" class:checked={item.checked} aria-current={item.checked}>
                      {#if item.icon !== undefined}<Icon name={item.icon} size={18} />{/if}
                      <span class="cut">{item.label}</span>
                    </div>
                  {/snippet}
                </DropdownMenu.Item>
              {/each}
            </div>
          </div>
        {/if}
      {/snippet}
    </DropdownMenu.Content>
  </DropdownMenu.Portal>
</DropdownMenu.Root>

<style>
  .menu {
    /* Bits UI gives its wrapper the same: above fixed table headers and the phone's player. */
    z-index: 35;
    min-width: 210px;
    max-width: 320px;
    max-height: min(420px, 80vh);
    overflow: auto;
    padding: 6px;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: color-mix(in oklab, var(--ink) 7%, var(--panel));
    box-shadow: 0 12px 34px rgb(0 0 0 / 0.35);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 11px;
    min-height: 38px;
    padding: 0 12px;
    border-radius: 9px;
    cursor: default;
    outline: none;
  }
  .item:global([data-highlighted]) {
    background: var(--hover);
    outline: none;
  }
  .menu :global(.split) {
    height: 1px;
    margin: 5px 8px;
    background: var(--line);
  }
  .checked {
    color: var(--accent);
    font-weight: 700;
  }
</style>
