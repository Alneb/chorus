<script lang="ts">
  // Which outside services work: how each stands now, and its last 24 hours. The numbers come only to administrators.
  import { api, type Schemas } from "../../api/client";
  import { must } from "../../data";
  import { day } from "../../format";
  import Again from "../Again.svelte";
  import Load from "../Load.svelte";
  type Service = Schemas["ServiceUptime"];
  const TITLES: [Schemas["ServicePurpose"], string][] = [["songs", "Songs"], ["facts", "Names, albums and pictures"], ["lyrics", "Lyrics"], ["listens", "Listens and recommendations"]];
  const STATES: Record<Schemas["UptimeState"], string> = { works: "Works", trouble: "Fails sometimes", down: "Not answering", waiting: "Asked us to wait", quiet: "Not asked" };
  let it: Schemas["Services"] | undefined = $state.raw();
  const load = async (): Promise<void> => { it = must(await api.GET("/api/services")); };
  const groups = $derived(TITLES.map(([purpose, title]) => ({ title, services: (it?.services ?? []).filter((s) => s.purpose === purpose) })).filter((g) => g.services.length > 0));

  const at = (ms: number): string => `${day(ms).toLowerCase()} at ${new Date(ms).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`;
  const share = (a: Schemas["Answers"]): string => a.asked === 0 ? "not asked" : `${Math.floor((a.answered * 100) / a.asked).toString()} % of ${a.asked.toLocaleString("en")} answered`;

  function lines(s: Service): string[] {
    const says: string[] = [];
    if (s.waiting_until !== null && s.waiting_until !== undefined) says.push(`Until ${at(s.waiting_until)}`);
    if (s.last_ok !== null && s.last_ok !== undefined) says.push(`Last answer ${at(s.last_ok)}`);
    if (s.detail) {
      says.push(`${share(s.detail.day)} today, ${share(s.detail.week)} this week`);
      const { failure, failed_at } = s.detail;
      if (failure !== null && failure !== undefined) says.push(`Last error${failed_at === null || failed_at === undefined ? "" : ` ${at(failed_at)}`}: ${failure}`);
    }
    if (s.name === "YouTube" && typeof it?.youtube_cookies === "boolean") says.push(it.youtube_cookies ? "The uploaded cookies work" : "YouTube no longer accepts the uploaded cookies");
    return says;
  }
</script>

<Load {load}>
  {#each groups as g, i (g.title)}
    <fieldset>
      <legend>{g.title}</legend>
      {#if i === 0}<p class="wide">The bars are the last 24 hours. An empty one: nobody asked.</p>{/if}
      <ul>
        {#each g.services as s (s.name)}
          <li>
            <span class="what">
              <span class="head"><span>{s.name}</span><b class:well={s.state === "works"}>{STATES[s.state]}</b></span>
              <span class="hours" aria-hidden="true">{#each s.hours as h, n (n)}<i class={h}></i>{/each}</span>
              {#each lines(s) as line (line)}<small>{line}</small>{/each}
            </span>
          </li>
        {/each}
      </ul>
    </fieldset>
  {:else}
    <fieldset><legend>Outside services</legend><p class="wide">No service was asked in the last week.</p></fieldset>
  {/each}
  <Again {load} />
</Load>

<style>
  .what {
    display: grid;
    flex: 1;
    gap: 4px;
  }
  .head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }
  b.well {
    color: var(--ink-soft);
    font-weight: 400;
  }
  .hours {
    display: grid;
    grid-auto-columns: 1fr;
    grid-auto-flow: column;
    gap: 2px;
    height: 16px;
  }
  /* The words say how it stands; the bars only help the eye. */
  .hours i {
    border: 1px solid var(--line);
    border-radius: 2px;
  }
  .hours .works,
  .hours .trouble,
  .hours .waiting {
    border-color: transparent;
    background: var(--accent);
  }
  .hours .trouble,
  .hours .waiting {
    opacity: 0.4;
  }
  .hours .down {
    border-color: transparent;
    background: var(--ink);
  }
</style>
