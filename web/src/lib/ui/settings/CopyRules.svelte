<script lang="ts">
  import { drop, ruleFor, rules, told, WISHES, wish, type Rule, type Wish } from "../../copyRules";
  import { changes } from "../../changes.svelte";
  import { notices } from "../../notices.svelte";
  import type { Ref } from "../../tidy";
  import Load from "../Load.svelte";
  import Named from "../tidy/Named.svelte";
  let all: Rule[] = $state.raw([]);
  const general = $derived(ruleFor(all, { level: "all" }));
  const narrower = $derived(all.filter((r) => r !== general));
  const load = async (): Promise<void> => { all = await rules(); };

  async function choose(w: Wish | undefined): Promise<void> {
    if (w !== undefined) await wish({ level: "all" }, w);
    else if (general !== undefined) await drop(general);
    await load();
    changes.saw("library");
  }

  async function remove(r: Rule): Promise<void> {
    await drop(r);
    await load();
    changes.saw("library");
  }

  function of(r: Rule): Ref | undefined {
    switch (r.target.level) {
      case "artist": return { kind: "artist", id: r.target.artist };
      case "album": return { kind: "release_group", id: r.target.album };
      case "edition": return { kind: "release", id: r.target.edition };
      case "all": return undefined;
    }
  }
</script>

<fieldset>
  <legend>When a song has several files</legend>
  <Load {load}>
    <label class="choice"><input type="radio" name="copies" checked={general === undefined} onchange={() => { notices.attempt(choose(undefined)); }} />The best one</label>
    {#each WISHES as [w, label] (w)}<label class="choice"><input type="radio" name="copies" checked={general?.prefer === w} onchange={() => { notices.attempt(choose(w)); }} />{label}</label>{/each}
    {#if general !== undefined && !WISHES.some(([w]) => w === general.prefer)}<p>Now: {told(general)}</p>{/if}
    {#if narrower.length > 0}
      <ul>
        {#each narrower as r (r.id)}
          {@const ref = of(r)}
          <li><span class="what"><span>{#if ref === undefined}Everything{:else}<Named it={ref} />{/if}</span><small>{told(r)}{r.network === "any" ? "" : r.network === "wifi" ? ", at home" : ", on mobile data"}</small></span>
            <button type="button" class="quiet small" onclick={() => { notices.attempt(remove(r)); }}>Remove</button></li>
        {/each}
      </ul>
    {/if}
  </Load>
</fieldset>
