<script lang="ts">
  import { api } from "../lib/api/client";
  import { player } from "../lib/player";
  import { LAYOUT_NAMES, LAYOUTS, MODE_NAMES, MODES, prefs, THEME_NAMES, THEMES } from "../lib/prefs.svelte";
  import PageHead from "../lib/ui/PageHead.svelte";
  const { user, admin }: { user: string; admin: boolean } = $props();

  async function signOut(): Promise<void> {
    await api.POST("/auth/logout");
    window.location.assign("/");
  }
</script>

<PageHead title="Settings" />
<div class="settings">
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
    <legend>Layout</legend>
    {#each LAYOUTS as l (l)}<label class="choice"><input type="radio" name="layout" value={l} bind:group={prefs.layout} />{LAYOUT_NAMES[l]}</label>{/each}
  </fieldset>
  <fieldset>
    <legend>Sound</legend>
    <label class="choice"><input type="checkbox" checked={player.levelling} onchange={(e) => { player.setLevelling(e.currentTarget.checked); }} />Play every song about as loud</label>
  </fieldset>
  <fieldset>
    <legend>Account</legend>
    <p>Signed in as <b>{user}</b>{admin ? ", an administrator" : ""}.</p>
    <button type="button" class="quiet" onclick={() => void signOut()}>Sign out</button>
  </fieldset>
</div>

<style>
  .settings {
    display: grid;
    gap: 26px;
    padding: 6px 28px 32px;
  }
  fieldset {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 22px;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    margin-bottom: 10px;
    padding: 0;
    font-size: var(--size-heading);
    font-weight: 700;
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
  .choice {
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 32px;
    cursor: pointer;
  }
  .choice input {
    width: 18px;
    height: 18px;
    margin: 0;
    accent-color: var(--accent);
  }
</style>
