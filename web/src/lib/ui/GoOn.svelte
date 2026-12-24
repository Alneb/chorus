<script lang="ts">
  // Whether the queue goes on as a radio around its last songs when it reaches its last one: the server's to do, so
  // it is the same on every device.
  import { api } from "../api/client";
  import { must } from "../data";
  import { notices } from "../notices.svelte";

  let on: boolean | undefined = $state();
  $effect(() => {
    void api.GET("/api/me/settings").then((r) => { on = r.data?.keep_playing; }).catch(() => undefined);
  });
  async function set(to: boolean): Promise<void> {
    on = must(await api.PATCH("/api/me/settings", { body: { keep_playing: to } })).keep_playing;
  }
</script>

{#if on !== undefined}
  <label class="choice go-on"><input type="checkbox" checked={on} onchange={(e) => { notices.save(e.currentTarget, !e.currentTarget.checked, set(e.currentTarget.checked)); }} />Go on as a radio when the queue ends</label>
{/if}
