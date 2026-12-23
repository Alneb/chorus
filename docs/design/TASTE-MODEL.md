# The taste model (plan) [G-183]

A model that learns what a person likes and proposes artists, albums and songs they don't know. This is
the plan, drafted on 2026-12-22; nothing of it is built yet. What exists is the blend of outside
sources ([DISCOVERY](DISCOVERY.md) §11), and the model joins it as one more source.

## In short
1. **A map of music**, learned from public listening data: songs and artists that the same people play
   lie close together.
2. **You on that map:** not one point but several, because one person likes several kinds of music.
3. **A picker** that chooses from what lies near, learns from what you play, skip and keep, and says why.

The map is made on a bigger computer and is a file of some tens of megabytes. Your own part is learned
on your server, and your history never leaves it.

## The data
| Source | What it gives | What it can't give |
|---|---|---|
| ListenBrainz's public listens | who played what and when: the only one that shows taste | little about songs few people play |
| MusicBrainz | ids that join the sources, band members, versions, release dates | taste |
| The Spotify catalogue | energy, mood, tempo and nine more numbers for each song; genres; who recorded with whom | who listens to what; anything after November 2025. Its popularity numbers are not used |
| Your server | your listens, skips, playlists, saves, ratings | anything about music you never met |

**A sample is enough.** The full ListenBrainz export is 111 GB, but its files can be read in part. One
of them was measured: 12.1 million listens, of which the three columns needed (person, song, time) take
147 MB of 439 MB. So 10 files are about 1.5 GB and 120 million listens, and 40 files about 6 GB. The sample
grows only while the test below still improves. It is deleted once the map is made.

## The architecture
```text
 made on an ordinary computer, every few months          on the server, every day
 ------------------------------------------------        ------------------------------------------
 public listens --> (1) song + artist map  --+
 catalogue ------> (2) content model --------+--> map file --> (3) your groups --> (4) candidates
 public listens --> (5a) ranker, trained on many people ---->  (5b) ranker + your outcomes
                                                                       |
                                              shelf, playlist <-- (6) list builder <-- the dial
                                                      |
                                                      +--> played, skipped, saved --> back to 3 and 5b
```

**What it aims at, in this order:** artists you don't know, each brought by one song; then songs that are
new to you; then unheard songs by artists you do know. The unit is always a song, because a song can be
tried in three minutes.

### 1. The map
- **Input:** one row for each person and song, with how often and when. People with fewer than 20 songs are
  left out, and so are songs with fewer than 10 listeners.
- **Weight:** `log(1 + plays)`, so 500 plays of one song don't drown the rest; heavy users are capped and
  hits weighed down.
- **Method:** weighted matrix factorisation, 128 numbers for each artist and each song. *Plain neighbours*
  (songs that share listeners) is the one to beat.
- **A song leans on its artist:** its place is the artist's place plus its own difference, and the difference
  counts more the more listeners it has. So a song with 15 listeners is still placed sensibly.

### 2. The content model
For music with too few listeners, above all new and small artists. A small neural network of two layers
reads what is known about a song and says where on the map it should lie. It learns from the songs whose
place is known. It reads:
- **sound:** the catalogue's 12 audio features, among them energy, mood (valence), tempo, danceability,
  acousticness, how instrumental, how live, and loudness;
- **facts:** genres, year, language, length;
- **company:** the places of the artists it was recorded with.

The audio features are in the catalogue file already (table `feature`, 47.2 million songs). Songs newer
than the catalogue go by facts and company only.

### 3. Your groups
- **Each song you played gets a weight:** `log(1 + plays)`, times an age factor that halves every year but
  never falls below 0.3. Skips count as said below. Hearts and ratings add when there are any, but
  nothing depends on them. **Most listened is the main signal.** Playlists count only while you still play
  them, so an old favourites folder says nothing by itself.
- **Skips weigh little, so that no echo chamber forms.** One skip says nothing. A song skipped early
  several times, on different days, with hardly a full play in between comes up less often. That touches
  this song only, not its artist or its kind, and it fades with time.
- **"Not for me" is the only hard no.** It takes out that song or that artist for good and leaves everything
  similar alone.
- **The songs are gathered into about 5 to 20 groups** on the map (Ward clustering). Each is stood for by
  real songs of yours, not by an average, as in [PinnerSage](https://arxiv.org/abs/2007.03634).
- **Each group knows its sound:** its usual range of energy, mood and tempo.

### 4. Candidates
For each group: the 200 nearest artists you don't know, with up to three songs each, and the 300 nearest
unheard songs. Today's sources add theirs. That makes a few thousand; what you dismissed or excluded goes
out first.

### 5. The ranker
It gives each candidate the chance that you would *take it up*: play it at least three times, on two
different days. About 20 clues go in:
- how near it is to the group, and how strong that group is now;
- how far its sound is from the group's usual range;
- how many sources agree, and which;
- how new the artist is to you; how many listeners it has on the map, and how sure its place is;
- genre, language and year against yours.

**It is trained on many people, not on one.** The public sample holds thousands of histories: go back to a
date in each, and see what that person later took up. That gives far more examples than one household. The
server then adjusts it slowly with your own outcomes. First as logistic regression, which can be read and
explained; boosted trees only if they are clearly better.

### 6. The list
A shelf of 30 songs. The dial moves the shares; this is the middle:

| Share | What |
|---|---|
| 18 | a song by an artist you don't know, one for each artist |
| 6 | a new song by an artist you have barely heard |
| 6 | an unheard song by an artist you know well |

- Every group gets places by its weight, and none more than a third.
- Three of the 30 are surprises from further away, marked as such.
- What was shown and not played rests for two weeks.
- **Why:** each song names the one or two of yours it lies nearest to.
- **Energy and mood** can become controls on the shelf ("calmer", "faster"), as the numbers are there.

### 7. The radio
A radio starts at an artist, a song, an album or one of your groups, and picks one song after another.
It was tried in a prototype first (2026-12-22), and this is what it showed:

- **How near two artists are** is, above all, who else plays both, counted by how many songs of each. The
  hidden numbers of the factorisation add a little. Genres and sound add nothing to *finding* near music;
  they are good for *not jumping*. On people the method had never seen, it put artists they play ahead of
  the others 71.5 times in 100, and 72.1 with the best mix of seven signals: the same within the error.
- **A link must be sure:** at least four people in common, and clearly more than chance. Else one
  listener's odd evening becomes a step.
- **The step before matters as much as the start.** Two artists without a genre in common are a weak step,
  metal beside no metal weaker. An artist without genres has those that most of its neighbours have.
- **A path** between two artists goes over the surest links, two songs for each artist on the way.

- **Who one knows and likes** is told by plays that fade, a few of each day
  ([who one likes](DISCOVERY.md#who-one-likes)). An artist heard one evening years ago is neither "an artist
  you play a lot" nor a reason for a step; one dropped for years belongs to "forgotten songs", not to the rest.

**Three controls,** always in sight. They are independent:

| Control | From | To |
|---|---|---|
| Wander | stays near the start | every step starts from the last one |
| New music | what you know | artists you never met |
| Language | doesn't matter | the start's language. A light push at first |

**Behind "More":** energy and how it changes, mood, years, famous or hidden, how often artists return,
forgotten songs, voice, library only or streams too, and what to leave out (live, long, a genre, an artist).
**Ready-made:** stay close, discover, memories, long journey, path to another artist.
**While it plays:** "More like this" and "Something else".

- The starting artist returns every sixth song, and an artist you play a lot may come back once.
- Never twice the same song, nor another version of it; no live or demo version unless asked for.
- Hated artists and songs never play. A skip only counts as *Your groups* says.

### In chorus
- **The map file:** one read-only SQLite file, 128 bytes for each song and artist. Half a million songs are
  about 64 MB, plus their ids.
- **For the radio** the file can hold each artist's nearest 60 with their nearness and the number of people in common,
  worked out where the map is made. The server then only reads rows, and no arithmetic over the whole map is needed.
- **The daily pass:** each of about 20 groups against half a million songs is some 1.3 billion small
  multiplications. How long that takes on a small home server is to be measured in T4.
- **Code:** the arithmetic in `chorus-domain`, the pass beside today's in `chorus-services`, and the maker
  as scripts outside the server.
- **Playing it:** the map speaks in MusicBrainz ids. A picked song goes through the matcher that already
  finds streams, and one that can't be found with certainty isn't shown.

## The test: does it beat what we have?
Go back in time. Give the model your history up to a date, and count how many of the artists and songs
you *later* took up are in its top 100. Several dates, the last one looked at only once, at the end.
- It is compared with today's blend, with ListenBrainz's similar artists alone, and with "what is popular".
- **No cheating:** the public data holds the tested person's own listens, so they are taken out, and so
  is everything after the date.
- It also counts how much is new, how many different artists appear, and how the rare kinds do.
- One history is little evidence, and it favours what older services already proposed. So a live test
  follows: the model's picks and today's picks are mixed on one shelf, and what gets played through or
  saved decides.

## The steps
| Step | Result | Goes on only if |
|---|---|---|
| T1 The test | today's suggestions have a score | the score is repeatable |
| T2 A first sample | 10 files read; how much of the library is on the map | enough of a person's songs are found there |
| T3 The simple maps | neighbours and factors, scored | one beats today's blend at finding new artists or songs |
| T3b The content model | places for songs with few listeners | hidden songs land near their real place |
| T4 In chorus | the map file, your groups, the picker, the reasons; one shelf, off until chosen | the daily pass is light enough for a small home server |
| T5 The live test | mixed shelf, outcomes counted | it holds up for some weeks |
| T6 The rest | the dial, radio from the map (prototype liked first), weekly playlist; then the sequence model | it beats the simple map by enough to be worth its cost |

If T3 fails, the work stops there: the test stays, and the better sources and the radar go ahead without
a model.

## Where it runs
- **Making the map:** outside chorus, with a script in this repository, on an ordinary computer without
  a graphics card. Again every few months for new music.
- **Using it:** inside chorusd, in Rust, in the daily pass that prepares suggestions.
- **Without the file** everything works as today.

## Risks
- **Few signals.** Hearts, ratings and skips are rare at first, so listens carry the weight.
- **The bubble.** A model that learns from its own picks narrows. The surprise places and the
  other sources stay, whatever the scores say.
- **Whose taste ListenBrainz shows.** Its listeners are not everybody. Some music will be thin on the map,
  and the test has to say which.
- **Licence.** The export carries its own licence file, to be read before any map is given to others.
