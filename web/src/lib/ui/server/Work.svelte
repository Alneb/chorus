<script lang="ts">
  // What the server does on its own: scrobbles waiting, MusicBrainz lookups.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count } from "../../format";
  import Again from "../Again.svelte";
  import Load from "../Load.svelte";
  const STATES: Record<Schemas["DeliveryState"], string> = { pending: "waiting", held: "held back", failed: "refused", sent: "sent" };
  const SINKS: Record<Schemas["Sink"], string> = { listenbrainz: "ListenBrainz", lastfm: "Last.fm" };
  let jobs: Schemas["JobsStatus"] | undefined = $state.raw();
  let accounts: Schemas["SinkDto"][] = $state.raw([]);

  const load = async (): Promise<void> => {
    jobs = must(await api.GET("/api/admin/jobs"));
    accounts = must(await api.GET("/api/admin/sinks"));
  };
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
      <Again {load} />
    {/if}
  </Load>
</fieldset>
