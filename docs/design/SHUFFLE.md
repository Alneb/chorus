# Shuffle and the two-layer queue

chorus keeps one queue per user on the server and shuffles it there, so every device plays the same order. This page
describes the queue, the five shuffles, and mixes. It is for people who build clients, for developers, and for
users who want to know why a song plays when it does. How devices share the queue is in [CONNECT](CONNECT.md).

## What a shuffle is

A shuffle is a **permutation of the list that plays**, stored beside the list's own order.

- In one pass each song plays once at most. A favourite comes earlier; it doesn't come twice.
- The list's own order never changes, so turning shuffle off returns to it exactly.
- Songs the user queued by hand are never shuffled.
- The server computes the order once and stores it with its seed. Devices never compute their own.

The user setting `shuffle_algorithm` (`PATCH /api/me/settings`) says what a client's shuffle button turns on:

| Value | Name | Order |
|---|---|---|
| `spread` | Balanced (default) | the same artist and album as far apart as possible, with a little of your taste |
| `weighted` | Favourites | what you love, rate high and play most; songs heard lately later |
| `forgotten` | Not heard in a long time | what you once heard often and haven't for months |
| `unplayed` | Never played | songs you never heard; then the ones unheard for longest |
| `pure` | Fully random | every order is equally likely; your taste has no part in it |

None of them hides a song because it was skipped. A song you marked as hated is left out by all but `pure`.

**Excluded songs.** A song that is excluded from shuffle and radio, itself or by its album or main artist, is left out by
every algorithm. The song the user started with always plays. If nothing is left, the list plays in its own order and the answer says so.

When the user excludes something while a shuffle or a mix plays, its songs still to come leave the queue at once
(`Queue::turn_away`). Songs in the user queue stay: somebody put them there. A radio does the same with the songs it placed.
Without the server the Android app does it by itself. Only the **main artist** counts: a song with an excluded guest still
plays, and the menu says so. The words are the same on the web (`awayWords`) and on Android (`awayChoice`).
**Why two lines and no "Less like this…":** the owner (2026-12-26) found neither the artist's line behind it nor the
difference between "never unasked", "hate" and "no more of this artist". *Hate* is now the heart's opposite, under *More…*.

## The algorithms

### Seeds

The client sends a 64-bit seed. The same list, taste, algorithm, seed and pass always give the same order. The generator is
PCG-64 (`Pcg64Mcg`), and chorus does the drawing and the Fisher–Yates shuffle itself. **Why:** an update of a library then
can't change stored orders. The test `seeded_orders_are_reproducible` fixes them.

### Pure

A Fisher–Yates shuffle. Two songs by one artist in a row are normal here.

### Spread

1. Songs are grouped by their first credited artist, and each artist's songs by album. All editions of an album count as
   one.
2. Each group is laid out evenly over the whole length from a random start, with a jitter of 0.1 of its distance.
3. The taste moves it a little: a song's place `q` (0 to 1) becomes `−ln(1 − q) / w`. Here `w` is the square root of the
   weight below, between 0.5 and 2. Songs of equal weight keep their places.
4. A last pass removes neighbours by the same artist. It reaches the unavoidable minimum: `max(0, 2·k − n − 1)` pairs
   for `k` songs by the largest artist among `n`.

In a list of one artist, the last pass keeps albums apart instead.

### Forgotten and never played

The same steps as spread, with another weight in step 3:

- **Forgotten:** `L × S × √listens × g`. `g` grows from 0 for a song heard in the last 30 days to 1 for one unheard for a
  year. What was never heard comes last.
- **Never played:** `L × S` for a song never heard. The others follow, by their forgotten weight.

### Weighted

Each song has a weight `w`. It gets the key `−ln(u) / w` with a random `u`, and the smallest key plays first. The chance of
a song to come first is its share of all weights. Then the last pass of spread runs.

<a id="weighted-shuffle-inputs"></a>
## Weighted-shuffle inputs

```text
w = min(W_MAX, L × S × H × R × P)
```

| Factor | From | Value |
|---|---|---|
| L | a loved song | `W_LOVE` = 3 |
| S | the rating, 1 to 5 stars | `W_RATING` = 0.25, 0.5, 1, 1.6, 2.5 |
| R | time since the last counted listen | from `R_FLOOR` = 0.05 back to 1, with `TAU` = 7 days |
| H | how much it was heard, lately above all | 0.625 for a song heard long ago, 1 on average and for one never heard |
| P | early skips in the last 90 days | 0.8 to 1 |

- A song that isn't loved, on a starred album or by a starred main artist, has L = √3. A song without a rating takes
  the square root of its album's value for S, or else of its main artist's.
- `R = 1 − (1 − R_FLOOR) × exp(−age / TAU)`. A song never heard has R = 1.
- `P = max(0.8, 0.95 ^ skips)`. Only skips within the first 30 seconds count, and one skip changes little.
- `H = (0.25 + ln(1 + f)) / 0.4`, where `f` counts the song's listens, each half as much after 120 days. A song never heard
  has `H = 1`: how much of the unknown a mix or a radio plays is not for this weight to say.
- `W_MAX` is 10.
- Favourites and Balanced use `H = u + ln(1 + f)` for all songs, with `u` = 0.005 for Favourites and 0.5 for Balanced. A
  loved, starred or highly rated song has at least `H = 1`.
- **Why `f`:** it was checked on twelve dates of one listener's history. It told a song they went on to play from one they
  didn't in 90 of 100 pairs. The weight before it, which counted finished plays of 90 days, did in 54. Among the songs of
  one artist that weight gave the ones played next no better chance than a blind draw; with `f` they have about 1.8 times
  that chance.
- Hated and excluded songs have weight 0.
- In a mix the server makes, an artist whose songs were skipped or heard to the end lately weighs up to a third less or
  more ([RADIO](RADIO.md#outside-the-radio)). The shuffle of an album or a playlist doesn't use this.

The constants are in `chorus_domain::shuffle`. They are not settings.

## The two-layer queue

The queue has two layers:

| Layer | Holds |
|---|---|
| **Context** | the list that plays: an album, a playlist, an artist's songs. It can be shuffled and repeated |
| **User queue** | songs added with "Play next" and "Add to queue". They play before the rest of the context |

It plays in this order: the current song, then the user queue, then the rest of the context. A user entry leaves the queue
when it has played, and the context goes on where it was. Starting a new context empties the user queue.

A context remembers where it came from: `album`, `album_group`, `playlist`, `artist`, `search`, `library`, `liked`, `mix`
or `tracks`.

| Limit | Value |
|---|---|
| Entries in all | 10,000 |
| User queue | 1,000 |
| History | 100 |

### QueueOp changes

These are the operations of `POST /api/queue`. The request and its answers are in [CONNECT](CONNECT.md#the-queue).

| `op` | Fields | Effect |
|---|---|---|
| `play_context` | `source`, `tracks`, `start`, `seed` | plays a list; empties the user queue |
| `replace` | `tracks`, `start` | the same with plain tracks |
| `append` | `tracks` | to the end of the user queue; starts playing when nothing does |
| `play_next` | `tracks` | to the front of the user queue |
| `insert` | `after`, `tracks` | into the context, after an entry |
| `fill` | `tracks`, `beside`, `after` | adds the songs of the context that were found later, before or after an entry |
| `remove` | `entries` | if the current entry goes, the next one becomes current |
| `move` | `entry`, `before` | within the user queue; `null` is its end. An entry of the context moves into the user queue |
| `arrange` | `entries`, `beside`, `after` | puts entries still to come beside another one, in the order given |
| `jump` | `entry` | plays an entry. In the user queue, the ones before it are dropped |
| `advance`, `previous` | `from` | to the next or the last entry, only if `from` is current |
| `set_shuffle` | `shuffle`, `seed` | an algorithm, or `null` for off |
| `set_repeat` | `repeat` | `off`, `all` or `one` |
| `clear_user_queue`, `clear` | | empties the user queue, or everything |

**Why `advance` names an entry:** two devices, or a device and a timer, may both report the end of a song. The second one
is refused instead of skipping a song.

An entry of the history can be played again with `jump`. It plays alone, and then the queue goes on.

### Shuffle and repeat while playing

- **On:** the current song stays, and all others are shuffled after it, including those already played.
- **Off:** the list goes on after the current song in its own order.
- **A new context** keeps the shuffle that was on.
- **Repeat all** makes a new order for each pass. The last songs of a pass don't come among the first of the next: for
  `n` songs, the last `min(n/4, 50)`.
- **Previous** goes back in the order that played. The native player restarts the song instead when more than 3 seconds
  have played.

### Subsonic play queue

Subsonic's queue is a flat list, so `savePlayQueue` is translated:

| The saved list | Effect |
|---|---|
| the same songs as the current queue | only the position and the current song change; the layers stay |
| other songs | a new context in the given order, shuffle off, user queue emptied |
| no songs | the queue is cleared |

A saved list can't carry the layers, the source, the shuffle, repeat or the history. `getPlayQueue` gives the queue as one
list.

### UI

Clients show the queue in sections: *Played*, *Now playing*, *Next in queue* with the number of user entries, and *Next
from: <name>* with the algorithm and the number of songs. In client-core this is `queue_view.rs`.

## The whole library

"Shuffle everything" plays every song of the library, however many there are [G-224]. The queue doesn't hold them all: it
holds the songs that play about now, and the server deals the others while it plays. Its source is
`{"kind": "library", "whole": true}`.

Where the library's lists show only a part, "On the server" or "On this device", the button says so and plays that part:
a plain list in a random order, which nothing is dealt to.

| Part of the queue | Songs |
|---|---|
| Played already | 100, as many as the history goes back |
| Still to come, after a deal | 300 |
| More are dealt when fewer are to come than | 100 |

- **Start.** A client sends the first songs, or as many as a queue may have; the server keeps the first 300.
- **What was dealt** is a bit for each recording, kept in the queue's own row beside the queue. No client sees it. It is
  written with the queue, so it survives a restart. A recording that is on two albums comes once.
- **A deal** draws from the songs that weren't dealt, with the shuffler of the queue. It is an edit of the queue like any
  other: the version goes up, and every device hears of it. It has no effect when somebody edits the queue meanwhile;
  that edit makes the server look again.
- **A song that is new in the library** comes in the same shuffle, and one that is gone doesn't.
- **A song taken out of the queue** doesn't come again in the same shuffle.
- **Shuffle off, or on again,** concerns only what is still to come. Off keeps the order it has: a list to go back to
  doesn't exist. With another algorithm, the songs to come are chosen again from all that are left.
- **Repeat all** begins again when every song was dealt. The songs still in the queue then come late in the new pass.
- **An older app** doesn't read `whole`. It shows the queue as it is, and the server deals all the same. An older app that
  starts a shuffle sends one list of up to 10,000 songs, as before.

## Random mixes

| Route | Gives |
|---|---|
| `GET /api/library/random-tracks` | a mix: the algorithm, the seed and the songs |
| `GET /api/library/shuffled` | the ids of the whole library, shuffled, each recording once; `size` of them, 10,000 at most |
| `GET /api/library/track-ids` | the ids of the whole library in order |

`random-tracks` takes `size` (50 by default, 500 at most), `from_year`, `to_year`, `genre` and `seed`. It uses the user's
algorithm. Subsonic's `getRandomSongs` gives the same mix.

## A mix around something

`GET /api/library/mix-around?item=<id>` makes a mix from the library around a song, an album or an artist, with `size` and
`seed` as above.

| Share | From |
|---|---|
| a half | the 100 artists nearest to it ([DISCOVERY](DISCOVERY.md) §11) |
| a quarter | the artist's own songs |
| a quarter | songs of the same genres |

A song starts its own mix, and no other version of it is in it. A playlist can't be the starting point. Subsonic's
`getSimilarSongs` and `getSimilarSongs2` and Jellyfin's instant mix use the same code. chorus's own apps start a [radio](RADIO.md) instead, which falls back to this
mix when it knows too little.

## Measured

`chorusd shuffle-metrics --user <name>` runs every algorithm over the library and prints one row for each algorithm and
key. It changes nothing.

| Option | Meaning | Default |
|---|---|---|
| `--user` | whose taste is used | required |
| `--runs` | orders for each row | 100 |
| `--seed` | the first seed | 1 |

| Column | Meaning | Best |
|---|---|---|
| adjacent | neighbours with the same key, mean and worst | 0 |
| run | the longest row of one key, mean and worst | 1 |
| gap | for each key, the closest repeat divided by the ideal distance `n/k` | 1.0 |
| 10-windows | the share of ten songs in a row that hold a key twice | 0 % |
| ms/order | the time for one order | |

The key is the artist or the album. Random orders set the scale: for `n` songs they have about `Σ k(k−1) / n`
neighbours by the same artist, where `k` is the number of songs of each artist. Spread brings this to 0 where the list
allows it.

## Tests

The algorithms are tested in `crates/chorus-domain/src/shuffle.rs`:

| Test | Holds |
|---|---|
| `seeded_orders_are_reproducible` | stored orders never change |
| `every_algorithm_is_a_permutation` | no song is lost or doubled |
| `pure_random_positions_are_uniform` | pure is fair |
| `weighted_first_pick_follows_weights` | the first song follows the weights |
| `zero_weight_never_appears` | hated and excluded songs stay out |
| `spread_reaches_the_unavoidable_minimum` | no avoidable neighbours |
| `spread_one_artist_spreads_albums` | one artist's albums are kept apart |
| `pass_boundary_keeps_the_tail_out_of_the_head` | repeat all doesn't replay the end at once |

The queue table, in `crates/chorus-domain/src/queue/tests.rs`:

| Test | Holds |
|---|---|
| `user_queue_plays_before_the_context` | the order of the layers |
| `user_queue_is_never_shuffled` | shuffle touches the context only |
| `shuffle_on_keeps_the_current_track_first_and_off_restores_the_order` | on and off |
| `advance_is_conditional` | two reports of one ending move once |
| `jump_into_the_user_queue_drops_the_entries_before_it` | jumps |
| `repeat_all_starts_a_new_pass_with_a_new_order` | repeat |
| `failed_edits_change_nothing` | a refused edit |
| `invariants_survive_any_edit_sequence` | every rule above, over random edits |

The whole library, in `crates/chorus-services/src/queue/deal_tests.rs`:

| Test | Holds |
|---|---|
| `every_song_comes_once_and_again_only_with_repeat` | no song twice before every other one |
| `edits_in_the_middle_lose_and_repeat_nothing` | remove, move, previous, another algorithm, off |
| `a_restart_goes_on_with_the_same_shuffle` | what was dealt is stored |
| `a_library_may_grow_and_shrink_meanwhile` | new songs come, lost ones don't |
| `any_other_list_is_left_alone` | only this queue is dealt to |

## Without the server

An app shuffles at once and by itself, and the server's order replaces it when its answer comes. The app knows from its
copy of the library whose the songs are, which are loved, starred, rated or hated, and which are kept out of shuffles
(`chorus_client_core::taste`). What was heard, when last and how often it was skipped it asks the server
(`GET /api/listens/counts`), twice a day at most, and keeps the answer. What it knew is kept with the edit until the
server has it, after a restart too, so the order stays the same when the edit is replayed, whatever was marked or played
meanwhile.

## In the code

| Part | Where |
|---|---|
| Algorithms and weights | `chorus_domain::shuffle` |
| The queue | `chorus_domain::queue`; what a shuffle knows of a song: `queue::TrackFacts` |
| The whole library | `chorus_domain::queue::whole`, `chorus_store::Deck`, `Queue::deal` in `crates/chorus-services/src/queue.rs` |
| Subsonic's queue | `crates/chorus-subsonic/src/queue.rs` |

## Limitations

- A shuffle made offline knows what was heard up to when the app last asked, twelve hours before its last sync at most.
- The songs of the whole library are dealt by the server. A phone that loses it in the middle of a shuffle has the songs
  in its queue, 300 at most.
- A shuffle of one genre holds 10,000 songs at most.
