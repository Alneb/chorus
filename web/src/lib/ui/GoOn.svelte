<script lang="ts">
  // Whether the queue goes on with similar songs when it reaches its last one: the server's to do, so
  // it is the same on every device. It finds them in the library, so a guest's queue just ends.
  import { api } from "../api/client";
  import { must } from "../data";
  import { notices } from "../notices.svelte";
  import { standing } from "../standing.svelte";

  let on: boolean | undefined = $state();
  $effect(() => {
    if (standing.guest) return;
    void api.GET("/api/me/settings").then((r) => { on = r.data?.keep_playing; }).catch(() => undefined);
  });
  async function set(to: boolean): Promise<void> {
    on = to;
    try {
      on = must(await api.PATCH("/api/me/settings", { body: { keep_playing: to } })).keep_playing;
    } catch (e) {
      on = !to;
      throw e;
    }
  }
</script>

{#if on !== undefined}
  <label class="choice go-on"><input type="checkbox" checked={on} onchange={(e) => { notices.attempt(set(e.currentTarget.checked)); }} />Go on with similar songs when the queue ends</label>
{/if}
