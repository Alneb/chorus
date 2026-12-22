<script lang="ts">
  // How each outside service has answered since the server started.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { ago, count } from "../../format";
  import Again from "../Again.svelte";
  import Load from "../Load.svelte";
  type Source = Schemas["SourceHealth"];
  const STATES: Record<Schemas["SourceState"], string> = { ok: "Answers", failing: "Not answering", waiting: "Asked us to wait", unused: "Not asked yet", off: "Not set up" };
  let sources: Source[] = $state.raw([]);
  const load = async (): Promise<void> => { sources = must(await api.GET("/api/admin/sources")); };

  function detail(s: Source): string {
    const parts: string[] = [];
    if (s.state === "waiting" && s.waiting_until !== null && s.waiting_until !== undefined) parts.push(`until ${new Date(s.waiting_until).toLocaleTimeString()}`);
    if (s.asked) {
      parts.push(`asked ${count(s.asked.hour, "time")} this hour, ${s.asked.day.toLocaleString()} today`);
      parts.push(`${s.asked.hour_unattended} of at most ${s.asked.most_unattended} an hour while nobody waited`);
      if (s.state === "waiting") parts.push(s.asked.plays_until ? `new songs from it play again after ${new Date(s.asked.plays_until).toLocaleTimeString()}` : "songs you play are still asked for");
    }
    if (s.last_ok !== null && s.last_ok !== undefined) parts.push(`last answer ${ago(s.last_ok)}`);
    if (s.ok_count + s.failed_count > 0) parts.push(`${count(s.ok_count, "answer")}, ${count(s.failed_count, "failure")} since the start`);
    if (s.state !== "ok" && s.failure !== null && s.failure !== undefined) parts.push(s.failure);
    return parts.join(" · ");
  }
</script>

<fieldset>
  <legend>Outside services</legend>
  <Load {load}>
    <ul>
      {#each sources as s (s.name)}
        <li><span class="dot {s.state}" aria-hidden="true"></span><span class="what"><span>{s.name}: {STATES[s.state]}</span><small>{detail(s)}</small></span></li>
      {:else}
        <li><small>No outside service has been asked since the server started.</small></li>
      {/each}
    </ul>
    <Again {load} />
  </Load>
</fieldset>

<style>
  /* The words say the state; the dot only helps the eye: filled answers, hollow doesn't. */
  .dot {
    flex: none;
    width: 10px;
    height: 10px;
    border: 2px solid var(--ink-soft);
    border-radius: 50%;
  }
  .dot.ok {
    border-color: var(--accent);
    background: var(--accent);
  }
  .dot.failing,
  .dot.waiting {
    border-color: var(--ink);
  }
</style>
