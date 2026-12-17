<script lang="ts">
  import { player } from "../lib/player";
  import { LAYOUT_NAMES, LAYOUTS, MODE_NAMES, MODES, prefs, THEME_NAMES, THEMES } from "../lib/prefs.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  import Account from "../lib/ui/settings/Account.svelte";
  import CopyRules from "../lib/ui/settings/CopyRules.svelte";
  import Devices from "../lib/ui/settings/Devices.svelte";
  import Listening from "../lib/ui/settings/Listening.svelte";
  import Scrobbling from "../lib/ui/settings/Scrobbling.svelte";
  import ThisDevice from "../lib/ui/settings/ThisDevice.svelte";
  import Totals from "../lib/ui/settings/Totals.svelte";
  import { href, type SettingsTab } from "../lib/router.svelte";
  import { standing } from "../lib/standing.svelte";
  const { user, admin, tab: asked }: { user: string; admin: boolean; tab: SettingsTab } = $props();
  const TABS: [SettingsTab, string][] = [["look", "Look"], ["playing", "Playing"], ["history", "Listening history"], ["apps", "Apps & passwords"], ["account", "Account"]];
  /** Scrobbling services and the library's totals are not a guest's. */
  const tabs = $derived(TABS.filter(([t]) => t !== "history" || !standing.guest));
  const tab = $derived(tabs.some(([t]) => t === asked) ? asked : "look");
</script>

<PageHead title="Settings" />
<div class="settings">
  <nav class="tabs" aria-label="Settings">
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
  <fieldset class="wide">
    <legend>Layout</legend>
    {#each LAYOUTS as l (l)}<label class="choice"><input type="radio" name="layout" value={l} bind:group={prefs.layout} />{LAYOUT_NAMES[l]}</label>{/each}
  </fieldset>
  {:else if tab === "playing"}
  <fieldset>
    <legend>Sound</legend>
    <label class="choice"><input type="checkbox" checked={player.levelling} onchange={(e) => { player.setLevelling(e.currentTarget.checked); }} />Play every song about as loud</label>
  </fieldset>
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
    align-items: end;
    justify-content: end;
    height: 72px;
    padding: 10px;
    border: 7px solid var(--wall);
    border-radius: var(--radius-panel);
    background: var(--panel);
    outline: 1px solid var(--line);
  }
  .swatch i {
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: var(--fill);
  }
  .on .swatch,
  input:focus-visible + .swatch {
    outline: 2px solid currentColor;
    outline-offset: 2px;
  }
</style>
