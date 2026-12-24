<script lang="ts">
  // The jobs the server does again and again by itself: how each last went, run it now, stop it.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { ago } from "../../format";
  import { notices } from "../../notices.svelte";
  import Again from "../Again.svelte";
  import Load from "../Load.svelte";
  type Job = Schemas["BackgroundJob"];
  let jobs: Job[] = $state.raw([]);
  const load = async (): Promise<void> => { jobs = must(await api.GET("/api/admin/background")); };

  async function run(j: Job): Promise<void> {
    jobs = must(await api.POST("/api/admin/background/run", { body: { name: j.name } }));
    notices.say(`${title(j)}: started`);
  }
  async function stop(j: Job): Promise<void> {
    jobs = must(await api.POST("/api/admin/background/stop", { body: { name: j.name } }));
    notices.say(`${title(j)}: stopped until its next time`);
  }

  const title = (j: Job): string => j.name.charAt(0).toUpperCase() + j.name.slice(1);
  const at = (ms: number): string => new Date(ms).toLocaleString([], { weekday: "short", hour: "2-digit", minute: "2-digit" });

  function detail(j: Job): string {
    const parts: string[] = [];
    if (j.began_at !== null && j.began_at !== undefined) parts.push(`running, began ${ago(j.began_at)}`);
    else if (j.state === "paused") parts.push("switched off in the settings");
    const ended = j.ended_at !== null && j.ended_at !== undefined ? ` ${ago(j.ended_at)}` : "";
    if (j.failure !== null && j.failure !== undefined) parts.push(`failed${ended}: ${j.failure}`);
    else if (ended !== "") parts.push(`last done${ended}`);
    if (j.next_at !== null && j.next_at !== undefined) parts.push(`next ${at(j.next_at)}`);
    return parts.join(" · ");
  }
</script>

<fieldset>
  <legend>What the server does by itself</legend>
  <Load {load}>
    <ul>
      {#each jobs as j (j.name)}
        <li>
          <span class="what"><span>{title(j)}</span><small>{detail(j)}</small></span>
          {#if j.can_stop}
            <button type="button" class="quiet small" aria-label="Stop {j.name}" onclick={() => { notices.attempt(stop(j)); }}>Stop</button>
          {:else if j.state === "waiting"}
            <button type="button" class="quiet small" aria-label="Run {j.name} now" onclick={() => { notices.attempt(run(j)); }}>Run now</button>
          {/if}
        </li>
      {/each}
    </ul>
    <Again {load} />
  </Load>
</fieldset>
