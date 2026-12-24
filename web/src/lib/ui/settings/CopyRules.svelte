<script lang="ts">
  import { drop, ruleFor, rules, told, WISHES, wish, type Rule, type Wish } from "../../copyRules";
  import { count } from "../../format";
  import { changes } from "../../changes.svelte";
  import { notices } from "../../notices.svelte";
  import type { Ref } from "../../tidy";
  import Load from "../Load.svelte";
  import Named from "../tidy/Named.svelte";
  let all: Rule[] = $state.raw([]);
  const general = $derived(ruleFor(all, { level: "all" }));
  /** On mobile data only: the apps say which network they are on, a browser can't. */
  const mobile = $derived(ruleFor(all, { level: "all" }, "mobile"));
  const narrower = $derived(all.filter((r) => r !== general && r !== mobile));
  /** Drawn again when a choice was refused, so that the dot goes back to what holds. */
  let refused = $state(0);
  const load = async (): Promise<void> => { all = await rules(); };

  async function choose(w: Wish | undefined, network: "any" | "mobile" = "any"): Promise<void> {
    const now = network === "any" ? general : mobile;
    try {
      if (w !== undefined) await wish({ level: "all" }, w, network);
      else if (now !== undefined) await drop(now);
    } catch (e) {
      refused++;
      throw e;
    }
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
  <details>
  <summary>When a song has several files <small>{general === undefined ? "The best one plays" : told(general)}{narrower.length > 0 ? ` · ${count(narrower.length, "exception")}` : ""}</small></summary>
  <Load {load}>
    {#key refused}
    <label class="choice"><input type="radio" name="copies" checked={general === undefined} onchange={() => { notices.attempt(choose(undefined)); }} />The best one</label>
    {#each WISHES as [w, label] (w)}<label class="choice"><input type="radio" name="copies" checked={general?.prefer === w} onchange={() => { notices.attempt(choose(w)); }} />{label}</label>{/each}
    {/key}
    {#if general !== undefined && !WISHES.some(([w]) => w === general.prefer)}<p>Now: {told(general)}</p>{/if}
    <label class="choice">On mobile data, in your apps
      <select class="field" value={mobile?.prefer ?? ""} onchange={(e) => { const to = e.currentTarget.value; notices.save(e.currentTarget, mobile?.prefer ?? "", choose(WISHES.find(([w]) => w === to)?.[0], "mobile")); }}>
        <option value="">The same</option>
        {#each WISHES as [w, label] (w)}<option value={w}>{label}</option>{/each}
        {#if mobile !== undefined && !WISHES.some(([w]) => w === mobile.prefer)}<option value={mobile.prefer}>{told(mobile)}</option>{/if}
      </select>
    </label>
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
  </details>
</fieldset>
