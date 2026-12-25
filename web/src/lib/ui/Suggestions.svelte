<script lang="ts">
  // What to hear next, under an empty search: what came out by artists the user likes, artists near the ones the user plays, albums they don't
  // have, songs they left behind.
  import { playLoose } from "../loose";
  import { api, type Schemas } from "../api/client";
  import { changes } from "../changes.svelte";
  import { albumShelf, learn, must, mustBeDone } from "../data";
  import { ago, released } from "../format";
  import { notices } from "../notices.svelte";
  import { href } from "../router.svelte";
  import { artistCard, type FoundCard } from "../found";
  import FoundCards from "./FoundCards.svelte";
  import Icon from "./Icon.svelte";
  import ListedSongs from "./ListedSongs.svelte";
  import Load from "./Load.svelte";
  import Praised from "./Praised.svelte";
  import Shelf from "./Shelf.svelte";
  import SongTable from "./SongTable.svelte";

  type Suggested = Schemas["SuggestedArtistDto"];
  let shelves: Schemas["DiscoverHome"]["shelves"] = $state.raw([]);
  let noSongs: Schemas["DiscoverHome"]["no_songs"] = $state();
  let reviewers: Schemas["ReviewerDto"][] = $state.raw([]);
  const praised = $derived(shelves.flatMap((s) => (s.kind === "praised" ? s.albums : [])));
  type Whose = Schemas["UserSettingsDto"]["songs_to_try"];
  const WHOSE: readonly [NonNullable<Whose>, string][] = [["both", "As they come"], ["familiar", "Artists you play first"], ["new", "New artists first"]];
  let whose: Whose = $state();
  let dismissed: readonly string[] = $state.raw([]);

  async function load(): Promise<void> {
    const [home, settings] = await Promise.all([api.GET("/api/discover/home"), api.GET("/api/me/settings")]);
    show(must(home));
    whose = settings.data?.songs_to_try;
  }

  function show(home: Schemas["DiscoverHome"]): void {
    ({ shelves, no_songs: noSongs, reviewers = [] } = home);
  }

  /** The magazines whose praise counts. What they praise may take the server some minutes to read. */
  async function trust(ids: string[]): Promise<void> {
    mustBeDone(await api.PATCH("/api/me/settings", { body: { reviewers: ids } }));
    show(must(await api.GET("/api/discover/home")));
  }

  /** The control between familiar and new: the day's list is put in another order at once. */
  async function first(to: string): Promise<void> {
    const it = WHOSE.find(([w]) => w === to)?.[0];
    if (it === undefined) return;
    whose = must(await api.PATCH("/api/me/settings", { body: { songs_to_try: it } })).songs_to_try;
    show(must(await api.GET("/api/discover/home")));
  }

  /** What people play named them, or a band's people and shared songs. */
  function why({ because, sources = [] }: Suggested): string {
    const names = new Intl.ListFormat("en-GB").format(because.map((b) => b.name));
    if (names === "") return "";
    return sources.some((s) => s === "listenbrainz" || s === "music_map") ? `people who play ${names} play them too` : `because you play ${names}`;
  }
  const card = (s: Suggested): FoundCard => artistCard(s.artist, why(s));

  const albumCard = (a: Schemas["SuggestedAlbumDto"], when = a.date?.slice(0, 4)): FoundCard => ({
    to: { page: "found", what: "album", at: a.at },
    title: a.title,
    note: [a.artist, when ?? ""].filter((x) => x !== "").join(" · "),
    cover: a.cover_url,
  });
  const newCard = (a: Schemas["SuggestedAlbumDto"]): FoundCard => albumCard(a, released(a.date));

  async function dismiss(a: Suggested["artist"], on: boolean): Promise<void> {
    mustBeDone(await api.POST("/api/discover/dismiss", { body: { mbid: a.mbid, dismissed: on } }));
    dismissed = on ? [...dismissed, a.mbid] : dismissed.filter((m) => m !== a.mbid);
    if (on) notices.say(`${a.name} won’t be suggested again.`, { label: "Undo", act: () => dismiss(a, false) });
  }
</script>

<Load on={changes.history} {load}>
  {#if shelves.every((s) => ("artists" in s ? s.artists : "albums" in s ? s.albums : "songs" in s ? s.songs : []).length === 0)}
    <p class="none">No suggestions yet. They are made once a day from what you play.</p>
  {/if}
  {#each shelves as s (s.kind)}
    {#if s.kind === "artists_for_you"}
      {@const artists = s.artists.filter((a) => !dismissed.includes(a.artist.mbid))}
      <FoundCards title="Artists for you" cards={artists.map(card)} row round>
        {#snippet corner(i)}
          {@const a = artists[i]}
          {#if a !== undefined}
            <button type="button" class="round no" aria-label="Don’t suggest {a.artist.name}" title="Don’t suggest again" onclick={() => { notices.attempt(dismiss(a.artist, true)); }}><Icon name="close" size={15} /></button>
          {/if}
        {/snippet}
      </FoundCards>
    {:else if s.kind === "new_releases"}
      <FoundCards title="New releases" note="the last month, by artists you like" cards={s.albums.map(newCard)} row />
    {:else if s.kind === "coming_releases"}
      <FoundCards title="Coming soon" note="announced by artists you like" cards={s.albums.map(newCard)} row />
    {:else if s.kind === "albums_for_you"}
      <FoundCards title="Albums you don’t have" note="by artists you play" cards={s.albums.map((a) => albumCard(a))} row />
    {:else if s.kind === "songs_for_you"}
      <h2>Songs to try <small>you never played these</small>
        {#if whose !== undefined}
          <select class="field" aria-label="Whose songs come first" value={whose} onchange={(e) => { notices.save(e.currentTarget, whose ?? "", first(e.currentTarget.value)); }}>
            {#each WHOSE as [is, says] (is)}<option value={is}>{says}</option>{/each}
          </select>
        {/if}
      </h2>
      <ListedSongs tracks={s.songs} cover={undefined} loose />
    {:else if s.kind === "rediscover" && s.songs.length > 0}
      {@const tracks = s.songs.map((x) => x.track)}
      <h2>Not heard for a while <small>last played {ago(Math.max(...s.songs.map((x) => x.last_at)))} or earlier</small></h2>
      <SongTable {tracks} play={(i) => { learn(tracks); playLoose(tracks.map((t) => t.id), i); }} />
    {/if}
  {/each}
  <Praised albums={praised} card={(a) => albumCard(a)} {reviewers} choose={trust} />
  {#if noSongs === "no_source"}
    <h2>Songs to try</h2>
    <p class="none">There are none: this server has no song file to choose them from, and you have no ListenBrainz account <a href={href({ page: "settings", tab: "history" })}>in your settings</a>. Either is enough.</p>
  {:else if noSongs === "not_yet"}
    <h2>Songs to try</h2>
    <p class="none">None yet. They are chosen once a day from the songs you play more than once.</p>
  {/if}
</Load>
<Load load={() => albumShelf("random")}>
  {#snippet children(albums)}<Shelf title="You have these too" note="picked at random from your library" {albums} />{/snippet}
</Load>

<style>
  h2 {
    padding: 14px 28px 8px;
  }
  h2 small {
    margin-inline-start: 10px;
    font-weight: 450;
  }
  h2 select {
    margin-inline-start: 10px;
    font-size: 0.8rem;
    font-weight: 450;
  }
  .none {
    padding: 14px 28px;
    color: var(--ink-soft);
  }
  .no {
    position: absolute;
    top: 4px;
    inset-inline-end: 4px;
    background: var(--panel);
    opacity: 0;
  }
  :global(.card):hover > .no,
  .no:focus-visible {
    opacity: 1;
  }
  @media (hover: none) {
    .no {
      opacity: 1;
    }
  }
</style>
