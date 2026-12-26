<script lang="ts">
  // The one menu. Bits UI gives it its keys, its place on the screen and its meaning to screen readers.
  // On a phone it is a sheet from the bottom edge with rows a thumb can hit (Spotify's, YouTube
  // Music's and Symfonium's long-press menus), over a dimmed page that closes it.
  import { DropdownMenu } from "bits-ui";
  import { tick } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import { marks, STARS } from "../marks.svelte";
  import Cover from "./Cover.svelte";
  import Icon from "./Icon.svelte";
  import { menu, type Item } from "./menu.svelte";

  /** Once this menu has closed: what it does may open the next one. */
  const after = (act: () => void) => (): void => { setTimeout(act); };
  const anchor = { getBoundingClientRect: () => menu.at };
  const quick = $derived(menu.inside === undefined ? menu.items.filter((i) => i.quick === true) : []);
  const rest = $derived(menu.inside?.opens ?? menu.items.filter((i) => i.quick !== true));
  let box: HTMLElement | undefined = $state();

  /** Into the lines behind one, or back out: the keyboard goes on at the line that was opened, or the first. */
  async function step(to: Item | undefined): Promise<void> {
    const from = menu.inside;
    menu.inside = to;
    await tick();
    const lines = [...(box?.querySelectorAll<HTMLElement>("[role=menuitem]") ?? [])];
    (to === undefined ? lines.find((l) => l.dataset["opens"] === from?.label) : lines[1])?.focus({ preventScroll: true });
  }
  /** As in every menu: right goes in, left comes out. */
  function arrows(e: KeyboardEvent): void {
    const on = rest.find((i) => i.opens !== undefined && e.target instanceof HTMLElement && e.target.dataset["opens"] === i.label);
    if (e.key === "ArrowRight" && on !== undefined) void step(on);
    else if (e.key === "ArrowLeft" && menu.inside !== undefined) void step(undefined);
    else return;
    e.preventDefault();
  }
  const sheet = new MediaQuery("max-width: 720px");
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
          {#if sheet.current}<div class="dim" aria-hidden="true"></div>{/if}
          <div {...wrapperProps} class:sheet={sheet.current}>
            <div {...props} class="menu" bind:this={box} onkeydowncapture={arrows}>
              {#if menu.inside !== undefined}
                <DropdownMenu.Item closeOnSelect={false} onSelect={() => { void step(undefined); }} textValue="Back">
                  {#snippet child({ props: row })}
                    <div {...row} class="item back" aria-label="Back"><Icon name="back" size={18} /><b>{menu.inside?.label.replace("…", "")}</b></div>
                  {/snippet}
                </DropdownMenu.Item>
              {:else if menu.about.name !== ""}
                <div class="about">
                  {#if menu.about.cover !== undefined}<div class="pic"><Cover url={menu.about.cover} name={menu.about.name} size={44} /></div>{/if}
                  <span class="whose"><b>{menu.about.name}</b>{#if menu.about.under}<small>{menu.about.under}</small>{/if}</span>
                </div>
              {/if}
              {#if quick.length > 0}
                <div class="quick">
                  {#each quick as item, i (i)}
                    <DropdownMenu.Item onSelect={after(item.act)} textValue={item.label}>
                      {#snippet child({ props: row })}
                        <div {...row} class="one" class:checked={item.checked} aria-current={item.checked}><Icon name={item.icon ?? "more"} size={21} fill={item.checked === true || item.icon === "play"} /><small>{item.label.replace("…", "")}</small></div>
                      {/snippet}
                    </DropdownMenu.Item>
                  {/each}
                </div>
              {/if}
              {#each rest as item, i (item)}
                {#if item.group !== undefined}<p class="group">{item.group}</p>
                {:else if item.split === true && (i > 0 || quick.length > 0)}<DropdownMenu.Separator class="split" />{/if}
                {#if item.stars !== undefined}
                  {@const of = item.stars}
                  {@const given = marks.stars(of) ?? 0}
                  <!-- The star already given takes the rating away. -->
                  <div class="stars" role="group" aria-label={item.label}>
                    {#each STARS as n (n)}
                      <DropdownMenu.Item closeOnSelect={false} onSelect={() => { marks.rate(of, n === given ? undefined : n); }} textValue="{n} of 5">
                        {#snippet child({ props: row })}
                          <div {...row} class="star" class:on={n <= given} role="menuitemradio" aria-checked={n === given} aria-label="{n} of 5"><Icon name="discover" fill={n <= given} size={20} /></div>
                        {/snippet}
                      </DropdownMenu.Item>
                    {/each}
                  </div>
                {:else}
                <DropdownMenu.Item closeOnSelect={item.opens === undefined} onSelect={item.opens === undefined ? after(item.act) : (): void => { void step(item); }} textValue={item.label}>
                  {#snippet child({ props: row })}
                    <div {...row} class="item" class:checked={item.checked} aria-current={item.checked} data-opens={item.opens === undefined ? undefined : item.label} aria-haspopup={item.opens === undefined ? undefined : "menu"}>
                      {#if item.icon !== undefined}<Icon name={item.icon} size={18} />{:else if rest.some((i) => i.icon !== undefined)}<span class="no-icon"></span>{/if}
                      <span class="says">{item.label}{#if item.note !== undefined}<small>{item.note}</small>{/if}</span>
                      {#if item.opens !== undefined}<span class="on"><Icon name="forth" size={16} /></span>{/if}
                    </div>
                  {/snippet}
                </DropdownMenu.Item>
                {/if}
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
    min-width: 264px;
    max-width: 320px;
    /* As long as the room it has; with little, it opens upwards. */
    max-height: min(560px, 80vh, max(320px, var(--bits-dropdown-menu-content-available-height, 80vh)));
    overflow: auto;
    padding: 6px;
    border: 1px solid var(--line);
    border-radius: var(--radius-panel);
    background: color-mix(in oklab, var(--ink) 7%, var(--panel));
    box-shadow: 0 12px 34px rgb(0 0 0 / 0.35);
  }
  .quick {
    display: grid;
    grid-auto-columns: minmax(0, 1fr);
    grid-auto-flow: column;
    gap: 4px;
  }
  .one {
    display: grid;
    align-content: start;
    justify-items: center;
    gap: 5px;
    padding: 10px 2px;
    border-radius: 9px;
    text-align: center;
    cursor: default;
    outline: none;
  }
  .one small {
    line-height: 1.2;
  }
  .one:global([data-highlighted]) {
    background: var(--hover);
  }
  .group {
    padding: 9px 12px 3px;
    color: var(--ink-soft);
    font-size: var(--size-small);
  }
  .about {
    display: flex;
    gap: 12px;
    align-items: center;
    padding: 8px 12px 10px;
  }
  .pic {
    flex: none;
    width: 44px;
  }
  .whose {
    display: grid;
    min-width: 0;
  }
  .about b,
  .about small {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    line-height: 1.3;
  }
  .about small {
    color: var(--ink-soft);
  }
  .back {
    margin-bottom: 4px;
  }
  .on {
    margin-inline-start: auto;
    color: var(--ink-soft);
  }
  .stars {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
  }
  .star {
    display: grid;
    place-items: center;
    min-height: 38px;
    border-radius: 9px;
    color: var(--ink-soft);
    cursor: default;
    outline: none;
  }
  .star:global([data-highlighted]) {
    background: var(--hover);
  }
  .star.on {
    color: var(--accent);
  }
  .sheet .star {
    min-height: 50px;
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
  /* In full: what is cut off can't be read anywhere else. */
  .says {
    min-width: 0;
    padding-block: 7px;
    line-height: 1.3;
    overflow-wrap: anywhere;
  }
  .says small {
    display: block;
    color: var(--ink-soft);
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
  .dim {
    position: fixed;
    z-index: 34;
    inset: 0;
    background: rgb(0 0 0 / 0.45);
  }
  /* Bits UI places the wrapper beside its anchor with an inline transform; a sheet ignores it. */
  .sheet {
    position: fixed !important;
    inset: auto 0 0 !important;
    transform: none !important;
    min-width: 0 !important;
  }
  .sheet .menu {
    max-width: none;
    max-height: 72dvh;
    padding: 10px 10px calc(10px + var(--safe-bottom));
    border-width: 1px 0 0;
    border-radius: 20px 20px 0 0;
  }
  .sheet .menu::before {
    content: "";
    display: block;
    width: 36px;
    height: 4px;
    margin: 0 auto 8px;
    border-radius: 2px;
    background: var(--line);
  }
  @media (prefers-reduced-motion: no-preference) {
    .sheet .menu {
      animation: sheet-rises 0.24s cubic-bezier(0.2, 0, 0, 1);
    }
    .dim {
      animation: dim-comes 0.2s;
    }
  }
  @keyframes sheet-rises {
    from {
      translate: 0 100%;
    }
  }
  @keyframes dim-comes {
    from {
      opacity: 0;
    }
  }
  /* Its words stand under the others' words. */
  .no-icon {
    flex: none;
    width: 18px;
  }
  .sheet .about b {
    font: var(--weight-title) 18px / 1.3 var(--font-title);
  }
  .sheet .item {
    min-height: 50px;
    gap: 14px;
    font-size: 16px;
  }
  .checked {
    color: var(--accent);
    font-weight: 700;
  }
</style>
