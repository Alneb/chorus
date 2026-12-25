<script lang="ts">
  // Files put where the person's rules say: the rules, checked as they are typed, then where each file
  // would go, then the moving, and putting them back. Nothing moves by itself.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { ago, count } from "../../format";
  import { notices } from "../../notices.svelte";
  import Load from "../Load.svelte";
  import { canUndo, Plan, type Work } from "./plan.svelte";
  import PlanActs from "./PlanActs.svelte";
  import RuleSets from "./RuleSets.svelte";
  type File = Schemas["MoveFileDto"];
  /** `admin`: may save the rules for good. */
  const { admin }: { admin: boolean } = $props();

  let saved: Schemas["MoveRules"] | undefined = $state.raw();
  let draft = $state("");
  let wrong: Schemas["MoveRulesChecked"] | undefined = $state.raw();
  let past: Work[] = $state.raw([]);
  const plan = new Plan<File>({
    page: async (id, state, after) => {
      const got = must(await api.GET("/api/moves/{id}", { params: { path: { id }, query: { ...(state === undefined ? {} : { state }), ...(after === undefined ? {} : { after }) } } }));
      return { work: got.move, files: got.files, next: got.next };
    },
    apply: async (m) => must(await api.POST("/api/moves/{id}/apply", { params: { path: { id: m.id } }, body: { plan_hash: m.plan_hash } })),
    undo: async (m) => must(await api.POST("/api/moves/{id}/undo", { params: { path: { id: m.id } } })),
    after: "failed",
  });

  /** A move that puts another one back. */
  const undoing = (m: Work): boolean => m.undoes !== null && m.undoes !== undefined;
  const list = async (): Promise<void> => { past = must(await api.GET("/api/moves")).filter((m) => m.done > 0 && !undoing(m)); };
  async function load(): Promise<void> {
    saved = must(await api.GET("/api/moves/rules"));
    draft = saved.rules;
  }

  // What was moved before, again once a move is over.
  $effect(() => { if (saved !== undefined && plan.work === undefined) notices.attempt(list()); });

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

  const look = (): Promise<void> => plan.look(async () => must(await api.POST("/api/moves", { body: { of: [], rules: draft } })), (m) => (m.planned > 0 ? "planned" : "refused"));
  async function save(rules: string | null): Promise<void> {
    must(await api.PATCH("/api/admin/settings", { body: { path_rules: rules } }));
    saved = must(await api.GET("/api/moves/rules"));
    draft = saved.rules;
    notices.say("These rules are used from now on");
  }
</script>

<Load {load}>
  {#if saved !== undefined}
    {@const start = saved.default}
    {#if plan.work === undefined}
      <p>Puts your files in tidy folders with tidy names. You see every move first, and can put it all back.</p>
      {#if draft === start}
        <details>
          <summary>What moves without rules of your own</summary>
          <p>Downloads go where new ones go now. Files in the folders Spotify and YTMusic go into artist, then year and album. All others stay, and so do names that differ only in capitals or in characters like <code>:</code> and <code>?</code>.</p>
        </details>
      {/if}
      <details open={draft !== start || problem !== undefined}>
        <summary>The rules</summary>
        <label class="rules"><small>They are read from the top: the first one that fits a file says where it goes</small>
          <textarea class="field" rows="13" spellcheck="false" autocapitalize="off" wrap="off" bind:value={draft} aria-invalid={problem !== undefined} aria-describedby="rules-problem"></textarea></label>
        <p id="rules-problem" role="status">{#if problem !== undefined}Line {wrong?.line ?? 1}: {problem}{/if}</p>
        <RuleSets sets={saved.sets ?? []} bind:draft inForce={saved.rules} sound={problem === undefined} {admin} saved={(sets) => { if (saved !== undefined) saved = { ...saved, sets }; }} />
        <details>
          <summary>What the rules can say</summary>
          <p>A rule is <code>when</code>, a condition and <code>:</code>, and under it <code>keep</code> (the file stays), <code>as downloads</code> (where a download of it would go now) or <code>path</code> and where it goes. The ending (.flac) is added for you.</p>
          <p>Conditions: <code>always</code>, <code>root in ["Spotify", "Rips"]</code> (the top folder it is in now), <code>type is soundtrack</code>, <code>codec is flac</code>, <code>path has "text"</code>, <code>compilation</code>, <code>multi_disc</code>, <code>downloaded</code> (chorus downloaded it itself). Join them with <code>and</code>, <code>or</code> and <code>not</code>.</p>
          <p><code>characters change</code> above the rules also gives new names to files whose names have characters some disks don’t take; <code>characters keep</code> leaves them.</p>
          <p>Fields: {#each ["root", "filed_under", "albumartist", "artist", "album", "title", "year", "original_year", "track", "disc", "disc_title", "type", "genre", "composer", "media", "codec"] as f (f)}<code>{`{${f}}`}</code> {/each}. <code>{"{track:02}"}</code> writes 04. <code>{"{albumartist:first}"}</code> is the letter an artist is sorted under, <code>{"{albumartist:sort}"}</code> writes “Beatles, The”; <code>:lower</code> and <code>:upper</code> change the case. What stands between <code>[</code> and <code>]</code> is left out when its field is unknown; <code>\[</code> is a bracket in the name.</p>
        </details>
      </details>
      <div class="plan-acts">
        <button type="button" class="go" disabled={plan.looking || problem !== undefined} onclick={() => { notices.attempt(look()); }}>{plan.looking ? "Looking at the files…" : "See what would move"}</button>
        {#if admin && draft !== saved.rules}<button type="button" class="quiet" disabled={problem !== undefined} onclick={() => { notices.attempt(save(draft)); }}>Use these from now on</button>{/if}
        {#if draft !== start}<button type="button" class="quiet" onclick={() => { draft = start; }}>Start from chorus’s own</button>{/if}
      </div>
    {:else}
      {@const m = plan.work}
      <p role="status">
        {#if m.state === "running"}Moving: {m.done + m.failed} of {count(m.planned + m.done + m.failed, "file")}…
        {:else if m.state === "planned"}{m.planned === 0 ? "Nothing to move." : `${count(m.planned, "file")} would move.`} {count(m.unchanged, "file")} {m.unchanged === 1 ? "is" : "are"} where {m.unchanged === 1 ? "it belongs" : "they belong"}.{m.refused > 0 ? ` ${count(m.refused, "file")} can’t be moved; each says why.` : ""}{m.planned > 0 ? " Nothing has been moved yet." : ""}
        {:else}{m.state === "stopped" ? "chorus was stopped on the way. " : ""}{undoing(m) ? "Put back" : "Moved"} {count(m.done, "file")}.{m.failed > 0 ? ` ${count(m.failed, "file")} stayed where ${m.failed === 1 ? "it was" : "they were"}${undoing(m) ? ": you can put the rest back from “Moved before”" : ", as the list says"}.` : ""}{/if}
      </p>
      {#if m.state === "planned" && m.planned > 0 && m.refused > 0}
        <div class="plan-acts">
          <button type="button" class="quiet small" aria-pressed={plan.shown === "planned"} onclick={() => { notices.attempt(plan.page(m.id, "planned")); }}>Would move</button>
          <button type="button" class="quiet small" aria-pressed={plan.shown === "refused"} onclick={() => { notices.attempt(plan.page(m.id, "refused")); }}>Can’t move</button>
        </div>
      {/if}
      {#if plan.files.length > 0}
        <ul>
          {#each plan.files as f (f.from)}
            <li><span class="what"><small>{f.from}</small>
              {#if f.state === "refused" || f.state === "failed"}<span>Stays: {f.note}</span>{:else}<span>→ {f.to}</span>{#if f.note !== null && f.note !== undefined}<small>{f.note}</small>{/if}{/if}
              {#if f.beside.length > 0}<small>with {f.beside.map((b) => b.from.slice(b.from.lastIndexOf("/") + 1)).join(", ")}</small>{/if}</span></li>
          {/each}
        </ul>
      {/if}
      <PlanActs {plan} go="Move {count(m.planned, "file")}" back="Put them back" />
    {/if}
    {#if past.length > 0 && plan.work === undefined}
      <h3>Moved before</h3>
      <ul>
        {#each past as p (p.id)}
          <li><span class="what"><span>{count(p.done, "file")}{p.into === undefined ? "" : ` to ${p.into}`}</span><small>{ago(p.created_at)}{canUndo(p) || p.state === "running" ? "" : ", put back"}</small></span>
            {#if canUndo(p)}<button type="button" class="quiet small" onclick={() => { notices.attempt(plan.undo(p)); }}>Put them back</button>{/if}</li>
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
</style>
