<script lang="ts">
  // Everybody's apps: when each was last used, and which may manage the server.
  import { api, type Schemas } from "../../api/client";
  import { must, mustBeDone } from "../../data";
  import { ago } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Load from "../Load.svelte";
  type Device = Schemas["DeviceDto"];
  let devices: Device[] = $state.raw([]);

  const load = async (): Promise<void> => {
    devices = must(await api.GET("/api/admin/devices")).filter((d) => !d.revoked);
  };

  async function remove(d: Device): Promise<void> {
    if (!(await ask.sure({ title: `Remove “${d.name}” of ${d.user}?`, text: "It can no longer sign in. What it played stays in their history.", action: "Remove" }))) return;
    mustBeDone(await api.DELETE("/api/admin/devices/{id}", { params: { path: { id: d.id } } }));
    await load();
  }
</script>

<fieldset>
  <legend>Everybody's apps</legend>
  <Load {load}>
  <ul>
    {#each devices as d (d.id)}
      <li><span class="what"><b class="cut">{d.name}</b><small>{d.user} · {d.last_seen_at === null || d.last_seen_at === undefined ? "never used" : `used ${ago(d.last_seen_at)}`}{d.scopes.includes("admin") ? " · manages the server" : ""}</small></span>
        <button type="button" class="quiet small" onclick={() => { notices.attempt(remove(d)); }}>Remove</button></li>
    {:else}<li><small>No apps yet. Each person connects theirs under Settings, Apps &amp; passwords.</small></li>{/each}
  </ul>
  </Load>
</fieldset>
