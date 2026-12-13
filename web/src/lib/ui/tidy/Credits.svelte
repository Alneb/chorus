<script lang="ts">
  // How a line of artists is read: "Simon & Garfunkel" is one, "Burial + Four Tet" are two.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { count } from "../../format";
  import { notices } from "../../notices.svelte";
  import Load from "../Load.svelte";
  let rules: Schemas["CreditRule"][] = $state.raw([]);
  let text = $state("");
  let names = $state("");

  const load = async (): Promise<void> => { rules = must(await api.GET("/api/library/credit-rules")); };

  /** Each name with what stands between it and the next one in the text. */
  function parts(whole: string, each: readonly string[]): Schemas["CreditPartIn"][] {
    let at = 0;
    const found = each.map((name) => {
      const start = whole.indexOf(name, at);
      if (start < 0) throw new Error(`“${name}” isn't in the line.`);
      at = start + name.length;
      return { name, start, end: at };
    });
    return found.map((f, i) => ({ name: f.name, join: whole.slice(f.end, found[i + 1]?.start ?? whole.length) }));
  }

  async function add(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    const each = names.split("\n").map((n) => n.trim()).filter((n) => n !== "");
    let body;
    try {
      body = { text: text.trim(), parts: parts(text.trim(), each) };
    } catch (wrong) {
      notices.say(wrong instanceof Error ? wrong.message : "That doesn't fit the line.");
      return;
    }
    const done = must(await api.PUT("/api/library/credit-rules", { body }));
    notices.say(`${count(done.credits_changed, "credit")} changed`);
    text = names = "";
    await load();
  }
</script>

<p>When chorus takes one artist for two, or two for one, say here who the line names.</p>
<Load {load}>
  <ul>{#each rules as r (r.text)}<li><span class="what"><b>{r.text}</b><small>{r.parts.map((p) => p.name).join(" and ")}</small></span></li>{/each}</ul>
  <form onsubmit={(e) => { notices.attempt(add(e)); }}>
    <input class="field" aria-label="The line as the files have it" placeholder="The line, as the files have it" bind:value={text} />
    <textarea class="field" rows="2" aria-label="The artists in it, one per line" placeholder="The artists in it, one per line" bind:value={names}></textarea>
    <button type="submit" class="quiet" disabled={text.trim() === "" || names.trim() === ""}>Add</button>
  </form>
</Load>

<style>
  textarea {
    flex: 1 1 220px;
    height: auto;
    padding: 9px 14px;
    font-family: inherit;
  }
</style>
