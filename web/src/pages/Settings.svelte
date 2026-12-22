<script lang="ts">
  import { FRAME_NAMES, FRAMES, LAYOUT_NAMES, LAYOUTS, MODE_NAMES, MODES, prefs, THEME_NAMES, THEMES } from "../lib/prefs.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Account from "../lib/ui/settings/Account.svelte";
  import CopyRules from "../lib/ui/settings/CopyRules.svelte";
  import Devices from "../lib/ui/settings/Devices.svelte";
  import Listening from "../lib/ui/settings/Listening.svelte";
  import Scrobbling from "../lib/ui/settings/Scrobbling.svelte";
  import Sound from "../lib/ui/settings/Sound.svelte";
  import ThisDevice from "../lib/ui/settings/ThisDevice.svelte";
  import Totals from "../lib/ui/settings/Totals.svelte";
  import { href, type SettingsTab } from "../lib/router.svelte";
  import { openInSight } from "../lib/ui/tabs";
  import { standing } from "../lib/standing.svelte";
  const { user, admin, tab: asked }: { user: string; admin: boolean; tab: SettingsTab } = $props();
  const TABS: [SettingsTab, string][] = [["look", "Look"], ["playing", "Playing"], ["history", "Listening history"], ["apps", "Apps & passwords"], ["account", "Account"]];
  /** Scrobbling services and the library's totals are not a guest's. */
  const tabs = $derived(TABS.filter(([t]) => t !== "history" || !standing.guest));
  const tab = $derived(tabs.some(([t]) => t === asked) ? asked : "look");
</script>

<PageHead title="Settings" />
<div class="settings">
  <nav class="tabs" aria-label="Settings" {@attach openInSight}>
    {#each tabs as [t, name] (t)}
      <a href={href({ page: "settings", tab: t })} aria-current={t === tab ? "page" : undefined}>{name}</a>
    {/each}
  </nav>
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
    {#each MODES as m (m)}<label class="choice"><input type="radio" name="mode" value={m} bind:group={prefs.mode} />{MODE_NAMES[m]}</label>{/each}
  </fieldset>
  <fieldset>
    <legend>Style</legend>
    {#each FRAMES as f (f)}<label class="choice"><input type="radio" name="frame" value={f} bind:group={prefs.frame} />{FRAME_NAMES[f]}</label>{/each}
    <label class="choice"><input type="checkbox" bind:checked={prefs.coverColour} />The player and albums take a little of the cover’s colour</label>
  </fieldset>
  <fieldset class="wide">
    <legend>Layout</legend>
    {#each LAYOUTS as l (l)}<label class="choice"><input type="radio" name="layout" value={l} bind:group={prefs.layout} />{LAYOUT_NAMES[l]}</label>{/each}
  </fieldset>
  {:else if tab === "playing"}
  <Sound />
  <Listening />
  <ThisDevice />
  {#if !standing.guest}<CopyRules />{/if}
  {:else if tab === "history"}
  <Scrobbling {admin} />
  <Totals />
  {:else if tab === "apps"}
  <Devices {admin} />
  {:else}
  <Account {user} {admin} />
  {/if}
</div>

<style>
  /* A phone has one layout. */
  @media (max-width: 720px) {
    .wide {
      display: none;
    }
  }
  .themes {
    display: flex;
    width: 100%;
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
