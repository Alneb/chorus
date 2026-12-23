<script lang="ts">
  // Files put where the person's rules say: the rules, checked as they are typed, then where each file
  // would go, then the moving, and putting them back. Nothing moves by itself.
  import { onDestroy } from "svelte";
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { untilOver } from "../../follow";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import Load from "../Load.svelte";
  type Move = Schemas["MoveDto"];
  type File = Schemas["MoveFileDto"];
  type State = Schemas["ItemState"];
  /** `admin`: may save the rules for good. */
  const { admin }: { admin: boolean } = $props();

  let saved: Schemas["MoveRules"] | undefined = $state.raw();
  let draft = $state("");
  let wrong: Schemas["MoveRulesChecked"] | undefined = $state.raw();
  let past: Move[] = $state.raw([]);
  let move: Move | undefined = $state.raw();
  let files: File[] = $state.raw([]);
  let next: number | null | undefined = $state();
  let shown: State = $state("planned");
  let looking = $state(false);
  let gone = false;
  onDestroy(() => { gone = true; });

  /** A move that puts another one back. */
  const undoing = (m: Move): boolean => m.undoes !== null && m.undoes !== undefined;
  const list = async (): Promise<void> => { past = must(await api.GET("/api/moves")).filter((m) => m.done > 0 && !undoing(m)); };
  async function load(): Promise<void> {
    saved = must(await api.GET("/api/moves/rules"));
    draft = saved.rules;
    await list();
  }

  $effect(() => {
    const rules = draft;
    if (saved === undefined) return;
    let old = false;
    const timer = setTimeout(() => {
      api.POST("/api/moves/rules/check", { body: { rules } }).then((r) => { if (!old && r.data !== undefined) wrong = r.data; }, () => undefined);
    }, 250);
    return () => { old = true; clearTimeout(timer); };
  });
  const problem = $derived(wrong?.problem ?? undefined);

  async function page(id: string, state: State, after?: number): Promise<void> {
    const got = must(await api.GET("/api/moves/{id}", { params: { path: { id }, query: after === undefined ? { state } : { state, after } } }));
    move = got.move;
    shown = state;
    files = after === undefined ? got.files : [...files, ...got.files];
    next = got.next;
  }

  async function look(): Promise<void> {
    looking = true;
    try {
      const m = must(await api.POST("/api/moves", { body: { of: [], rules: draft } }));
      await page(m.id, m.planned > 0 ? "planned" : "refused");
    } finally {
      looking = false;
    }
  }

  /** Until it is over, or this page is left (the server goes on). */
  async function follow(it: Move): Promise<void> {
    move = it;
    files = [];
    next = undefined;
    if (it.state === "running") await untilOver(async () => { await page(it.id, "failed"); return move?.state !== "running"; }, () => gone, 1000);
    await list();
  }

  const apply = async (m: Move): Promise<void> => { await follow(must(await api.POST("/api/moves/{id}/apply", { params: { path: { id: m.id } }, body: { plan_hash: m.plan_hash } }))); };
  const undo = async (m: Move): Promise<void> => { await follow(must(await api.POST("/api/moves/{id}/undo", { params: { path: { id: m.id } } }))); };
  async function save(rules: string | null): Promise<void> {
    must(await api.PATCH("/api/admin/settings", { body: { path_rules: rules } }));
    saved = must(await api.GET("/api/moves/rules"));
    draft = saved.rules;
    notices.say("Rules saved");
  }
  const back = (m: Move): boolean => m.undone_by !== null && m.undone_by !== undefined;
</script>

<Load {load}>
  {#if saved !== undefined}
    {@const start = saved.default}
    {#if move === undefined}
      <p>chorus can put your music files in tidy folders and give them tidy names. First you see where each file would go, and nothing is touched until you say so. No file is ever written over, and you can put everything back afterwards. Plays, loves and playlists stay with their songs.</p>
      {#if draft === start}<p>As chorus comes, it puts what it downloaded itself where downloads go now, and the other files in the folders Spotify and YTMusic in order (artist, then year and album, then the song). It leaves all others alone, and names that differ only in capitals or in characters like <code>:</code> and <code>?</code> too. You can change that with rules.</p>{/if}
      <details open={draft !== start || problem !== undefined}>
        <summary>The rules</summary>
        <label class="rules"><small>They are read from the top: the first one that fits a file says where it goes</small>
          <textarea class="field" rows="13" spellcheck="false" autocapitalize="off" wrap="off" bind:value={draft} aria-invalid={problem !== undefined} aria-describedby="rules-problem"></textarea></label>
        <p id="rules-problem" role="status">{#if problem !== undefined}Line {wrong?.line ?? 1}: {problem}{/if}</p>
        <details>
          <summary>What the rules can say</summary>
          <p>A rule is <code>when</code>, a condition and <code>:</code>, and under it <code>keep</code> (the file stays), <code>as downloads</code> (where a download of it would go now) or <code>path</code> and where it goes. The ending (.flac) is added for you.</p>
          <p>Conditions: <code>always</code>, <code>root in ["Spotify", "Rips"]</code> (the top folder it is in now), <code>type is soundtrack</code>, <code>codec is flac</code>, <code>path has "text"</code>, <code>compilation</code>, <code>multi_disc</code>, <code>downloaded</code> (chorus downloaded it itself). Join them with <code>and</code>, <code>or</code> and <code>not</code>.</p>
          <p><code>characters change</code> above the rules also gives new names to files whose names have characters some disks don’t take; <code>characters keep</code> leaves them.</p>
          <p>Fields: {#each ["root", "filed_under", "albumartist", "artist", "album", "title", "year", "original_year", "track", "disc", "disc_title", "type", "genre", "composer", "media", "codec"] as f (f)}<code>{`{${f}}`}</code> {/each}. <code>{"{track:02}"}</code> writes 04. What stands between <code>[</code> and <code>]</code> is left out when its field is unknown; <code>\[</code> is a bracket in the name.</p>
        </details>
      </details>
      <div class="acts">
        <button type="button" class="go" disabled={looking || problem !== undefined} onclick={() => { notices.attempt(look()); }}>{looking ? "Looking at the files…" : "See what would move"}</button>
        {#if admin && draft !== saved.rules}<button type="button" class="quiet" disabled={problem !== undefined} onclick={() => { notices.attempt(save(draft)); }}>Save these rules</button>{/if}
        {#if draft !== start}<button type="button" class="quiet" onclick={() => { draft = start; }}>Start from chorus’s own</button>{/if}
      </div>
    {:else}
      {@const m = move}
      <p role="status">
        {#if m.state === "running"}Moving: {m.done + m.failed} of {count(m.planned + m.done + m.failed, "file")}…
        {:else if m.state === "planned"}{m.planned === 0 ? "Nothing to move." : `${count(m.planned, "file")} would move.`} {count(m.unchanged, "file")} {m.unchanged === 1 ? "is" : "are"} where {m.unchanged === 1 ? "it belongs" : "they belong"}.{m.refused > 0 ? ` ${count(m.refused, "file")} can’t be moved; each says why.` : ""}{m.planned > 0 ? " Nothing has been moved yet." : ""}
        {:else}{m.state === "stopped" ? "chorus was stopped on the way. " : ""}{undoing(m) ? "Put back" : "Moved"} {count(m.done, "file")}.{m.failed > 0 ? ` ${count(m.failed, "file")} stayed where ${m.failed === 1 ? "it was" : "they were"}${undoing(m) ? ": you can put the rest back from “Moved before”" : ", as the list says"}.` : ""}{/if}
      </p>
      {#if m.state === "planned" && m.planned > 0 && m.refused > 0}
        <div class="acts">
          <button type="button" class="quiet small" aria-pressed={shown === "planned"} onclick={() => { notices.attempt(page(m.id, "planned")); }}>Would move</button>
          <button type="button" class="quiet small" aria-pressed={shown === "refused"} onclick={() => { notices.attempt(page(m.id, "refused")); }}>Can’t move</button>
        </div>
      {/if}
      {#if files.length > 0}
        <ul>
          {#each files as f (f.from)}
            <li><span class="what"><small>{f.from}</small>
              {#if f.state === "refused" || f.state === "failed"}<span>Stays: {f.note}</span>{:else}<span>→ {f.to}</span>{#if f.note !== null && f.note !== undefined}<small>{f.note}</small>{/if}{/if}
              {#if f.beside.length > 0}<small>with {f.beside.map((b) => b.from.slice(b.from.lastIndexOf("/") + 1)).join(", ")}</small>{/if}</span></li>
          {/each}
        </ul>
      {/if}
      <div class="acts">
        {#if next !== null && next !== undefined}{@const after = next}<button type="button" class="quiet" onclick={() => { notices.attempt(page(m.id, shown, after)); }}>Show more</button>{/if}
        {#if m.state === "planned" && m.planned > 0}<button type="button" class="go" onclick={() => { notices.attempt(apply(m)); }}>Move {count(m.planned, "file")}</button>{/if}
        {#if (m.state === "done" || m.state === "stopped") && m.done > 0 && !undoing(m) && !back(m)}<button type="button" class="quiet" onclick={() => { notices.attempt(undo(m)); }}>Put them back</button>{/if}
        {#if m.state !== "running"}<button type="button" class="quiet" onclick={() => { move = undefined; files = []; }}>Close</button>{/if}
      </div>
    {/if}
    {#if past.length > 0 && move === undefined}
      <h3>Moved before</h3>
      <ul>
        {#each past as p (p.id)}
          <li><span class="what"><span>{count(p.done, "file")}</span><small>{ago(p.created_at)}{back(p) ? ", put back" : ""}</small></span>
            {#if !back(p) && p.state !== "running"}<button type="button" class="quiet small" onclick={() => { notices.attempt(undo(p)); }}>Put them back</button>{/if}</li>
        {/each}
      </ul>
    {/if}
  {/if}
</Load>

<style>
  .rules {
    display: grid;
    gap: 5px;
  }
  textarea {
    font-family: ui-monospace, monospace;
    font-size: 0.85rem;
    line-height: 1.5;
    resize: vertical;
    overflow-x: auto;
  }
  .what {
    overflow-wrap: anywhere;
  }
  summary {
    cursor: pointer;
    padding: 8px 0;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
