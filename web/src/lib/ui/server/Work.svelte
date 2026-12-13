<script lang="ts">
  // What the server does on its own, and everybody's apps.
  import { api, type Schemas } from "../../api/client";
  import { must, mustBeDone } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Load from "../Load.svelte";
  type Device = Schemas["DeviceDto"];
  const STATES: Record<Schemas["DeliveryState"], string> = { pending: "waiting", held: "held back", failed: "refused", sent: "sent" };
  const SINKS: Record<Schemas["Sink"], string> = { listenbrainz: "ListenBrainz", lastfm: "Last.fm" };
  let jobs: Schemas["JobsStatus"] | undefined = $state.raw();
  let accounts: Schemas["SinkDto"][] = $state.raw([]);
  let devices: Device[] = $state.raw([]);

  const load = async (): Promise<void> => {
    jobs = must(await api.GET("/api/admin/jobs"));
    accounts = must(await api.GET("/api/admin/sinks"));
    devices = must(await api.GET("/api/admin/devices")).filter((d) => !d.revoked);
  };

  async function remove(d: Device): Promise<void> {
    if (!(await ask.sure({ title: `Remove “${d.name}” of ${d.user}?`, text: "It can no longer sign in. What it played stays in their history.", action: "Remove" }))) return;
    mustBeDone(await api.DELETE("/api/admin/devices/{id}", { params: { path: { id: d.id } } }));
    await load();
  }
</script>

<fieldset>
  <legend>Background work</legend>
  <Load {load}>
    {#if jobs !== undefined}
      <ul>
        {#each jobs.outbox as o, i (i)}<li><span class="what"><span>{count(o.count, o.listens ? "listen" : "love")} {STATES[o.state]}</span><small>{o.user}, {SINKS[o.sink]}</small></span></li>
        {:else}<li><small>No scrobbles are waiting.</small></li>{/each}
        {#each accounts as a (a.id)}<li><span class="what"><span>{a.user} scrobbles to {SINKS[a.protocol]} as {a.account_name}</span><small>{a.state === "needs_auth" ? "wants a new sign-in" : a.enabled ? "on" : "off"}{a.last_error === null || a.last_error === undefined ? "" : ` · ${a.last_error.text}`}</small></span></li>{/each}
        <li><span class="what"><span>{count(jobs.musicbrainz.due, "song name")} to look up at MusicBrainz</span><small>{jobs.musicbrainz.matched.toLocaleString()} found, {jobs.musicbrainz.waiting.toLocaleString()} asked again later</small></span></li>
      </ul>
      <button type="button" class="quiet small" onclick={() => { notices.attempt(load()); }}>Look again</button>
    {/if}
  </Load>
</fieldset>
<fieldset>
  <legend>Everybody's apps</legend>
  <ul>
    {#each devices as d (d.id)}
      <li><span class="what"><b class="cut">{d.name}</b><small>{d.user} · {d.last_seen_at === null || d.last_seen_at === undefined ? "never used" : `used ${ago(d.last_seen_at)}`}</small></span>
        <button type="button" class="quiet small" onclick={() => { notices.attempt(remove(d)); }}>Remove</button></li>
    {/each}
  </ul>
</fieldset>
