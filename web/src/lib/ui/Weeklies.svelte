<script lang="ts">
  // The playlists ListenBrainz makes for this person every week: whether they come here.
  import { api } from "../api/client";
  import { changes } from "../changes.svelte";
  import { must } from "../data";
  import { notices } from "../notices.svelte";

  let on: boolean | undefined = $state();
  $effect(() => {
    void api.GET("/api/me/settings").then((s) => { on = s.data?.lb_weeklies; }, () => undefined);
  });

  async function turn(to: boolean): Promise<void> {
    on = must(await api.PATCH("/api/me/settings", { body: { lb_weeklies: to } })).lb_weeklies;
    if (on) notices.say("They come in a moment when your ListenBrainz account is connected here, and then every week.");
    changes.saw("playlists");
  }
</script>

{#if on !== undefined}
  <label><input type="checkbox" checked={on} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, turn(e.currentTarget.checked)); }} />Bring in the playlists ListenBrainz makes for me every week</label>
{/if}

<style>
  label {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 0 28px 16px;
    color: var(--ink-soft);
  }
  @media (max-width: 720px) {
    label {
      padding-inline: 18px;
    }
  }
</style>
