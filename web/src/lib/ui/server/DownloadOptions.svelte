<script lang="ts">
  // Where downloaded songs go and what they are called, with an example while it is typed, and their format.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { FORMAT_ORDER, formatOf } from "../../downloads";
  import { notices } from "../../notices.svelte";
  import { href } from "../../router.svelte";
  interface Props {
    o: Schemas["ServerSettingsDto"];
    names: Record<Schemas["ServerSettingKey"], string>;
    change: (body: Schemas["ServerSettingsPatch"]) => Promise<void>;
  }
  const { o, names, change }: Props = $props();
  let patternDraft: string | null = $state(null);
  let preview: Schemas["PatternPreview"] | undefined = $state.raw();

  async function look(pattern: string, format: Schemas["DownloadFormat"]): Promise<void> {
    try {
      preview = must(await api.POST("/api/downloads/preview", { body: { pattern, format } }));
    } catch {
      preview = undefined;
    }
  }

  const patternText = $derived(patternDraft ?? o.download_pattern ?? "");
  const formatChoice = (v: string): Schemas["DownloadFormat"] => FORMAT_ORDER.find((f) => f === v) ?? "original";
  $effect(() => {
    const fallback = o.download_pattern_default ?? o.download_pattern ?? "";
    const pattern = patternText.trim() === "" ? fallback : patternText.trim();
    const format = o.download_format ?? "original";
    const timer = setTimeout(() => { look(pattern, format).catch(() => undefined); }, 250);
    return () => { clearTimeout(timer); };
  });
</script>

<fieldset>
  <legend>Downloads</legend>
  <label class="choice">{names.download_dir}
    <input class="field" value={o.download_dir ?? ""} placeholder="The first music folder" spellcheck="false" onchange={(e) => { const dir = e.currentTarget.value.trim(); notices.attempt(change({ download_dir: dir === "" ? null : dir })); }} /></label>
  <label class="choice">{names.download_pattern}
    <input class="field" value={patternText} placeholder={o.download_pattern_default} spellcheck="false" oninput={(e) => { patternDraft = e.currentTarget.value; }} onchange={(e) => { const pattern = e.currentTarget.value.trim(); notices.attempt(change({ download_pattern: pattern === "" ? null : pattern }).then(() => { patternDraft = null; })); }} /></label>
  {#if preview !== undefined}
    <p role="status">
      {#if preview.problem !== null && preview.problem !== undefined}<span class="problem">{preview.problem}</span>
      {:else if preview.example !== null && preview.example !== undefined}<small>Example: <code>{preview.folder !== null && preview.folder !== undefined ? `${preview.folder}/${preview.example}` : preview.example}</code></small>{/if}
    </p>
  {/if}
  <details>
    <summary>What the pattern can say</summary>
    <small class="hint"><code>{"{source}"}</code>, <code>{"{albumartist}"}</code>, <code>{"{artist}"}</code>, <code>{"{album}"}</code>, <code>{"{year}"}</code>, <code>{"{disc}"}</code>, <code>{"{track}"}</code>, <code>{"{title}"}</code>, <code>{"{genre}"}</code>. <code>[…]</code> is left out when empty; a number can pad as <code>{"{track:02}"}</code>; <code>{"{albumartist:first}"}</code> is an artist’s letter.</small>
  </details>
  <label class="choice">{names.download_format}
    <select class="field" value={o.download_format ?? "original"} onchange={(e) => { notices.save(e.currentTarget, o.download_format ?? "original", change({ download_format: formatChoice(e.currentTarget.value) })); }}>
      {#each FORMAT_ORDER as f (f)}<option value={f}>{formatOf(f).name}</option>{/each}
    </select></label>
  <small>{formatOf(o.download_format).cost} <a href={href({ page: "downloads" })}>See the Downloads page</a>.</small>
</fieldset>

<style>
  .hint {
    color: var(--ink-soft);
    line-height: 1.4;
  }
  .problem {
    color: var(--accent);
  }
</style>
