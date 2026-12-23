<script lang="ts">
  // The music folders and the scan that reads them.
  import { api, type Schemas } from "../../api/client";
  import { curation } from "../../curation.svelte";
  import { must } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import { ask } from "../ask.svelte";
  import Icon from "../Icon.svelte";
  import Load from "../Load.svelte";
  import { menu } from "../menu.svelte";
  type Dir = Schemas["LibraryDirDto"];
  const STAGES: Record<Schemas["ScanStage"], string> = {
    walk: "Looking for files", diff: "Comparing with the library", read: "Reading files", identify: "Finding what belongs together", sweep: "Tidying up", relink: "Linking listens",
  };

  let dirs: Dir[] = $state.raw([]);
  let last: Schemas["ScanReportDto"] | null | undefined = $state.raw();
  let path = $state("");

  const load = async (): Promise<void> => {
    dirs = must(await api.GET("/api/admin/library-dirs"));
    const now = must(await api.GET("/api/admin/scans"));
    last = now.last;
    curation.scan = now.running ?? null;
  };

  async function scan(): Promise<void> {
    curation.scan = must(await api.POST("/api/admin/scans")).running ?? null;
  }

  // It ends at its next file; the events say when.
  async function stop(): Promise<void> {
    curation.scan = must(await api.DELETE("/api/admin/scans")).running ?? null;
  }

  async function add(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    must(await api.POST("/api/admin/library-dirs", { body: { path: path.trim() } }));
    path = "";
    await load();
    await scan();
  }

  async function change(d: Dir, body: Schemas["LibraryDirPatch"]): Promise<void> {
    must(await api.PATCH("/api/admin/library-dirs/{id}", { params: { path: { id: d.id } }, body }));
    await load();
  }

  async function rename(d: Dir): Promise<void> {
    const label = await ask.name({ title: "Rename the folder", text: "Only its name here: the folder itself stays as it is.", action: "Rename", name: d.label });
    if (label !== undefined) await change(d, { label });
  }

  async function remove(d: Dir): Promise<void> {
    const text = `Its ${count(d.files, "file")} leave the library and stay where they are. Loves, playlists and history are kept, and return with the files.`;
    if (!(await ask.sure({ title: `Take out “${d.label}”?`, text, action: "Take out" }))) return;
    must(await api.DELETE("/api/admin/library-dirs/{id}", { params: { path: { id: d.id } } }));
    await load();
  }

  function more(e: MouseEvent, d: Dir): void {
    menu.open(e, [
      { label: "Rename…", act: () => { notices.attempt(rename(d)); } },
      { label: d.enabled ? "Pause" : "Read it again", act: () => { notices.attempt(change(d, { enabled: !d.enabled })); } },
      { label: "Take out…", act: () => { notices.attempt(remove(d)); } },
    ]);
  }

  function told(r: Schemas["ScanReportDto"]): string {
    if (r.state === "failed") return `The last scan failed ${ago(r.started_at)}: ${r.note ?? "no reason given"}`;
    const parts = [`${count(r.seen, "file")} seen`, `${r.new.toLocaleString()} new`, r.gone > 0 ? `${r.gone.toLocaleString()} gone` : "", r.errors > 0 ? `${count(r.errors, "file")} could not be read` : ""];
    return `Last scan ${ago(r.started_at)}: ${parts.filter((x) => x !== "").join(", ")}`;
  }
</script>

<fieldset>
  <legend>Music folders</legend>
  {#key curation.scans}
    <Load {load}>
      <ul>
        {#each dirs as d (d.id)}
          <li>
            <span class="what"><b class="cut">{d.label}</b><small class="cut">{d.path} · {count(d.files, "file")}{d.enabled ? "" : " · paused"}</small></span>
            <button type="button" class="round" aria-label="More about {d.label}" onclick={(e) => { more(e, d); }}><Icon name="more" /></button>
          </li>
        {:else}<li><small>None yet: name the folder with your music, as the server sees it.</small></li>{/each}
      </ul>
      <form onsubmit={(e) => { notices.attempt(add(e)); }}>
        <input class="field" aria-label="Folder on the server" placeholder="/srv/music" autocomplete="off" spellcheck="false" bind:value={path} />
        <button type="submit" class="quiet" disabled={path.trim() === ""}>Add folder</button>
      </form>
      {#if curation.scan !== null}
        {@const s = curation.scan}
        <p role="status">{STAGES[s.stage]}{#if s.total !== null && s.total !== undefined}: {s.done.toLocaleString()} of {s.total.toLocaleString()}{:else if s.done > 0}: {s.done.toLocaleString()}{/if}</p>
        <progress max={s.total ?? undefined} value={s.total === null || s.total === undefined ? undefined : s.done} aria-label="Scan"></progress>
        <button type="button" class="quiet small" onclick={() => { notices.attempt(stop()); }}>Stop</button>
      {:else}
        <button type="button" class="quiet" onclick={() => { notices.attempt(scan()); }}>Scan now</button>
        {#if last !== null && last !== undefined}<small>{told(last)}</small>{/if}
      {/if}
    </Load>
  {/key}
</fieldset>

<style>
  progress {
    flex: 1 1 200px;
    height: 6px;
    accent-color: var(--accent);
  }
</style>
