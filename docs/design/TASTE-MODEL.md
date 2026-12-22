# The taste model (plan) [G-183]

A model that learns what a person likes and proposes artists, albums and songs they don't know. This is
the plan, drafted on 2026-12-22; nothing of it is built. What exists is the blend of outside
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
| The Spotify catalogue file | genres, who recorded with whom, which songs exist | who listens to what; anything after November 2025. Its popularity numbers are not used |
| Your server | your listens, skips, playlists, saves, ratings | anything about music you never met |

**A sample is enough.** The full ListenBrainz export is 111 GB, but its files can be read in part. One
of them was measured: 12.1 million listens, of which the three columns needed (person, song, time) take
147 MB of 439 MB. So 10 files are about 1.5 GB and 120 million listens, and 40 files about 6 GB. The sample
grows only while the test below still improves. It is deleted once the map is made.

## The parts
**1. The map.** Three candidates, simplest first; the best in the test wins:
- *neighbours*: songs scored by how many listeners they share;
- *factors*: the same data pressed into about 64 to 128 numbers per song and artist;
- *a sequence model* (a small transformer) that reads the order of plays. Tried last: in a large
  published music test, plain neighbours were slightly ahead of it on the small data set, and it led the
  factor model on the largest ([Yambda](https://arxiv.org/html/2505.22238v2)).

Very popular songs are weighed down, or everything would lie close to the hits. A song needs several
different listeners to be on the map, so that no single person's history can be read from the file.

**2. Your taste.** Your listens fall into a handful of groups on the map. Each has a weight: recent
plays count more, old favourites never vanish, and early skips count a little against. Every group gets
places, so the biggest one doesn't fill the page.

**3. Music few people play.** A new or rare song has no place on the map yet. It borrows one from its
artist, the people it was recorded with, and its genres. Listening to the audio itself is a possible
extension, only if this proves too weak.

**4. The picker.** Candidates come from the map and from today's sources. A small model orders them by
closeness to your groups, how many sources agree, genre, and how new the artist is to you. Then the rules
that exist already apply: nothing you dismissed, few per artist, some places kept for surprises.
- **The dial**, familiar to adventurous, moves how far from your groups it may look.
- **The reason** is the favourites of yours nearest to the pick: "because you play A and B".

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
| T4 In chorus | the map file, your groups, the picker, the reasons; one shelf, off until chosen | the daily pass is light enough for a small home server |
| T5 The live test | mixed shelf, outcomes counted | it holds up for some weeks |
| T6 The rest | the dial, radio from the map, weekly playlist; then the sequence model | it beats the simple map by enough to be worth its cost |

If T3 fails, the work stops there: the test stays, and the better sources and the radar go ahead without
a model.

## Where it runs
- **Making the map:** outside chorus, with a script in this repository, on an ordinary computer without
  a graphics card. Again every few months for new music.
- **Using it:** inside chorusd, in Rust, in the daily pass that prepares suggestions. Comparing one
  person with half a million songs is one pass over about 32 MB (64 small numbers each).
- **Without the file** everything works as today.

## Risks
- **Few signals.** Hearts, ratings and skips are rare at first, so listens carry the weight.
- **The bubble.** A model that learns from its own picks narrows. The surprise places and the
  other sources stay, whatever the scores say.
- **Whose taste ListenBrainz shows.** Its listeners are not everybody. Some music will be thin on the map,
  and the test has to say which.
- **Licence.** The export carries its own licence file, to be read before any map is given to others.
