# Taste model

This page describes a design of which the [radio](RADIO.md) and its map of artists are built [G-183]. The rest is an idea. The model would learn what a person likes and
propose artists and songs they don't know. It would join today's blend of outside sources
([DISCOVERY](DISCOVERY.md) §11) as one more source. The page is for developers.

## Idea

1. **A map of music** is learned from public listening data. Songs and artists that the same people play lie close
   together.
2. **A person is several places on that map**, because one person likes several kinds of music.
3. **A ranker** chooses from what lies near, learns from what is played, skipped and kept, and says why.

The map is made outside chorus and is one file. The personal part is computed on the server, and a listening history
never leaves it.

## Data

| Source | Gives | Lacks |
|---|---|---|
| ListenBrainz's public listens | who played what and when | songs that few people play |
| MusicBrainz | ids that join the sources, members, versions, dates | taste |
| The catalogue file ([CATALOGUE](CATALOGUE.md)) | audio features, genres, who recorded with whom | who listens to what |
| The server | listens, skips, playlists, loves and ratings | music the user never met |

A sample of the public listens is enough. It is deleted once the map is made.

## Parts

**Map.** Weighted matrix factorisation gives each artist and song 128 numbers. Plays count by their logarithm. A song
starts at its artist's place and moves away from it the more listeners it has. A plain list of neighbours is the
baseline to beat.

**Content model.** A small network places songs with too few listeners. It reads audio features, genres, year, language,
length and the artists of the recording.

**Groups.** The user's songs are gathered into about 5 to 20 groups, each represented by real songs. Plays are the main
signal and fade with time, as described under [who one likes](DISCOVERY.md#who-one-likes). A single skip says nothing.
"Not for me" removes a song or an artist and leaves everything similar alone.

**Candidates.** For each group: the nearest unknown artists with a few songs each, and the nearest unheard songs. The
other sources add theirs.

**Ranker.** It estimates the chance that the user takes a song up: at least three plays on two days. It is trained on many
public histories and adjusted slowly with the user's own outcomes. Logistic regression comes first, because it can be
explained.

**List.** A shelf of 30 songs. No group takes more than a third, a few songs come from further away, and what was shown
and not played rests for two weeks. Each song names the ones of the user's it lies nearest to.

| Share | What |
|---|---|
| 18 | songs by artists the user doesn't know, one for each |
| 6 | new songs by artists they have barely heard |
| 6 | unheard songs by artists they know well |

**Radio.** Built, with a map of artists: [Radio](RADIO.md).

### What sound tells

The catalogue file knows tempo, energy, mood and six more such numbers of its songs. They don't choose among an artist's
songs, because they hardly say which ones somebody plays [G-387]. Measured on 250 listeners of the public data and 1,004
artists: how often a song played twice or more stands before another one of the same artist (0.5 is chance).

| Order by | Right |
|---|---|
| How popular the song is | 0.750 |
| How near it sounds to what the listener plays of other artists | 0.521 |
| Both, in the best mixture tried | 0.751 |

## Where it would run

- **Making the map:** scripts outside the server, on an ordinary computer, every few months.
- **Using it:** inside chorusd, in the daily pass that prepares suggestions. The map is a read-only SQLite file of
  128 bytes for each song and artist.
- **Without the file**, suggestions work as they do today.

## How it is judged

The model gets a history up to a date. The test counts how many of the artists and songs that the person took up later are
among its first 100. It is compared with today's blend, with ListenBrainz's similar artists and with plain popularity.
The tested person's listens and everything after the date are removed from the public data first. A shelf that mixes both
kinds of picks follows, and what is played or saved decides.

## Risks

- **Few signals.** Loves, ratings and skips are rare at first, so plays carry the weight.
- **Narrowing.** A model that learns from its own picks narrows. The other sources and the songs from further away stay
  in the list, whatever the scores say.
- **Whose taste the data shows.** Some music is thin in the public listens, and the test has to show which.
- **Licence.** The terms of the public data are to be read before a map is given to others.
