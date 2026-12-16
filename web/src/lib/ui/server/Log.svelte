<script lang="ts">
  // The server's recent warnings and errors (the last 500 since it started), so nobody needs a shell.
  import { SvelteMap } from "svelte/reactivity";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { day } from "../../format";
  import { notices } from "../../notices.svelte";
  import Again from "../Again.svelte";
  import Load from "../Load.svelte";
  let lines: Schemas["LogLine"][] = $state.raw([]);
  let errorsOnly = $state(false);
  let words = $state("");
  const load = async (): Promise<void> => {
    lines = must(await api.GET("/api/admin/log", { params: { query: errorsOnly ? { level: "error" } : {} } }));
  };
  const shown = $derived.by(() => {
    const w = words.trim().toLowerCase();
    const found = w === "" ? lines : lines.filter((l) => `${l.message} ${l.target} ${l.fields}`.toLowerCase().includes(w));
    // The same thing again and again is one line: the newest, with how often.
    const one = new SvelteMap<string, { line: Schemas["LogLine"]; times: number }>();
    for (const line of found) {
      const key = `${line.level} ${line.target} ${line.message}`;
      const before = one.get(key);
      if (before === undefined) one.set(key, { line, times: 1 });
      else before.times++;
    }
    return [...one.values()];
  });
  const when = (at: number): string => `${day(at)} ${new Date(at).toLocaleTimeString()}`;
</script>

<fieldset>
  <legend>Warnings and errors</legend>
  <label class="choice"><input type="checkbox" bind:checked={errorsOnly} onchange={() => { notices.attempt(load()); }} /> Errors only</label>
  <input class="field" type="search" placeholder="Find in the log" aria-label="Find in the log" bind:value={words} />
  <Load {load}>
    <ul class="log">
      {#each shown as { line: l, times }, i (i)}
        <li class={l.level}>
          <span class="what"><span><b>{l.level === "error" ? "Error" : "Warning"}</b> {l.message}{times > 1 ? ` (${String(times)} times)` : ""}</span>
            <small>{when(l.at)} · {l.target}{l.fields === "" ? "" : ` · ${l.fields}`}</small></span>
        </li>
      {:else}
        <li><small>{lines.length === 0 ? "Nothing went wrong since the server started." : "Nothing matches."}</small></li>
      {/each}
    </ul>
    <Again {load} />
  </Load>
</fieldset>

<style>
  .log li {
    padding-left: 10px;
    border-left: 3px solid var(--line);
  }
  .log li.error {
    border-left-color: var(--ink);
  }
  .log small {
    overflow-wrap: anywhere;
  }
</style>
