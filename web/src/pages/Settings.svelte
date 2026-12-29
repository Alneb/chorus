<script lang="ts">
  import { FRAME_NAMES, FRAMES, LAYOUT_NAMES, LAYOUTS, MODE_NAMES, MODES, prefs, THEME_NAMES, THEMES } from "../lib/prefs.svelte";
  import { standing } from "../lib/standing.svelte";
  import { notices } from "../lib/notices.svelte";
  import { offline } from "../lib/offline.svelte";
  import { reportProblem } from "../lib/report";
  import Icon from "../lib/ui/Icon.svelte";
  import type { IconName } from "../lib/ui/icons";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Sections from "../lib/ui/Sections.svelte";
  import Account from "../lib/ui/settings/Account.svelte";
  import CopyRules from "../lib/ui/settings/CopyRules.svelte";
  import Devices from "../lib/ui/settings/Devices.svelte";
  import Listening from "../lib/ui/settings/Listening.svelte";
  import Scrobbling from "../lib/ui/settings/Scrobbling.svelte";
  import Services from "../lib/ui/settings/Services.svelte";
  import Sound from "../lib/ui/settings/Sound.svelte";
  import ThisDevice from "../lib/ui/settings/ThisDevice.svelte";
  import Totals from "../lib/ui/settings/Totals.svelte";
  import { href, type SettingsTab } from "../lib/router.svelte";
  const { user, admin, tab: asked }: { user: string; admin: boolean; tab: SettingsTab } = $props();
  const TABS: [SettingsTab, string, IconName][] = [["look", "Look", "albums"], ["playing", "Playing", "volume"], ["history", "Scrobbling & history", "history"], ["apps", "Apps & passwords", "device"], ["services", "Outside services", "globe"], ["account", "Account", "person"]];
  const tab = $derived(TABS.some(([t]) => t === asked) ? asked : "look");
</script>

<PageHead title="Settings">
  {#snippet acts()}{#if !offline.away}<button type="button" class="quiet" onclick={() => { notices.attempt(reportProblem()); }}><Icon name="flag" />Report a problem</button>{/if}{/snippet}
</PageHead>
<Sections label="Settings" tabs={TABS.map(([t, name, icon]) => ({ to: href({ page: "settings", tab: t }), name, icon, open: t === tab }))}>
  {#if tab === "look"}
  <fieldset>
    <legend>Colours</legend>
    <div class="themes">
      {#each THEMES as t (t)}
        <label data-theme-name={t} class:on={prefs.theme === t}>
          <input type="radio" name="theme" value={t} bind:group={prefs.theme} />
          <span class="swatch"><i></i></span>{THEME_NAMES[t]}
        </label>
      {/each}
    </div>
  </fieldset>
  <fieldset>
    <legend>Light or dark</legend>
    <div class="segments">
      {#each MODES as m (m)}<label><input type="radio" name="mode" value={m} bind:group={prefs.mode} />{MODE_NAMES[m]}</label>{/each}
    </div>
    <label class="choice"><input type="checkbox" bind:checked={prefs.coverColour} />The player and albums take a little of the cover’s colour</label>
  </fieldset>
  <fieldset>
    <legend>Style</legend>
    <div class="pictures">
      {#each FRAMES as f (f)}
        <label class="shape"><input type="radio" name="frame" value={f} bind:group={prefs.frame} />
          <span class="shot {f}" aria-hidden="true"><i class="side"></i><i class="page"></i><i class="bar"></i></span><b>{FRAME_NAMES[f]}</b><small>{f === "sheet" ? "One rounded page" : "Thin lines between the parts"}</small></label>
      {/each}
    </div>
  </fieldset>
  <fieldset class="wide">
    <legend>Layout</legend>
    <div class="pictures">
      {#each LAYOUTS as l (l)}
        <label class="shape"><input type="radio" name="layout" value={l} bind:group={prefs.layout} />
          <span class="shot sheet {l}" aria-hidden="true"><i class="side"></i><i class="page"></i><i class="bar"></i></span><b>{LAYOUT_NAMES[l]}</b><small>{l === "panes" ? "Places at the side, the player below" : "The player and the places above the page"}</small></label>
      {/each}
    </div>
  </fieldset>
  {:else if tab === "playing"}
  <Sound />
  <ThisDevice />
  <Listening />
  {#if !standing.guest}<CopyRules />{/if}
  {:else if tab === "history"}
  <Scrobbling {admin} />
  {:else if tab === "apps"}
  <Devices {admin} />
  {:else if tab === "services"}
  <Services />
  {:else}
  <Account {user} {admin} />
  <Totals />
  {/if}
</Sections>

<style>
  /* A phone has one layout. */
  @media (max-width: 720px) {
    fieldset.wide {
      display: none;
    }
  }
  .shape {
    display: grid;
    gap: 2px;
    cursor: pointer;
  }
  .shape input {
    position: absolute;
    opacity: 0;
  }
  .shape small {
    color: var(--ink-soft);
  }
  .shot {
    display: grid;
    grid-template: "side page" 1fr "bar bar" 16px / 34px 1fr;
    gap: 4px;
    height: 96px;
    margin-bottom: 7px;
    padding: 5px;
    border-radius: var(--radius-control);
    background: var(--wall);
    outline: 1px solid var(--line);
  }
  .shot.wide {
    grid-template: "bar" 26px "side" 10px "page" 1fr / 1fr;
  }
  .side {
    grid-area: side;
  }
  .page {
    grid-area: page;
  }
  .bar {
    grid-area: bar;
  }
  .shot i {
    border-radius: 3px;
    background: color-mix(in oklab, var(--ink) 16%, transparent);
  }
  .shot.sheet .page {
    border-radius: 8px;
    background: var(--panel);
  }
  .shot.lines {
    gap: 0;
    padding: 0;
    overflow: hidden;
  }
  .shot.lines i {
    border: solid color-mix(in oklab, var(--ink) 40%, transparent);
    border-width: 0;
    border-radius: 0;
    background: none;
  }
  .shot.lines .side {
    border-right-width: 1px;
  }
  .shot.lines .bar {
    border-top-width: 1px;
  }
  .shape :checked + .shot,
  .shape input:focus-visible + .shot {
    outline: 2px solid currentColor;
    outline-offset: 2px;
  }
  .themes {
    display: flex;
    width: 100%;
    padding: 4px 0 8px;
    flex-wrap: wrap;
    gap: 12px;
  }
  .themes label {
    display: grid;
    gap: 7px;
    width: 112px;
    font-size: 14px;
    font-weight: 600;
    cursor: pointer;
  }
  .themes input {
    position: absolute;
    opacity: 0;
  }
  .swatch {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 72px;
    border: solid var(--wall);
    border-width: 5px 5px 20px 26px;
    border-radius: var(--radius-panel);
    background: var(--panel);
    outline: 1px solid var(--line);
  }
  .swatch i {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    background: var(--fill);
  }
  .on .swatch,
  input:focus-visible + .swatch {
    outline: 2px solid currentColor;
    outline-offset: 2px;
  }
  @media (max-width: 720px) {
    .themes {
      display: grid;
      grid-template-columns: repeat(auto-fill, minmax(76px, 1fr));
      gap: 14px 10px;
    }
    .themes label {
      width: auto;
      font-size: 13px;
    }
    .swatch {
      height: 58px;
      border-width: 4px 4px 16px 18px;
    }
  }
</style>
