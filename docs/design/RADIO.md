# Radio

How a radio chooses its songs, how it learns, and how to give a server the map of music it uses. For administrators and
developers. How to use one is in [Playing](../guide/PLAYING.md#radio).

A radio is the user's own [queue](CONNECT.md#the-queue), kept filled by the server. It is no second player: its songs can
be moved, added to and taken out as in any queue, every app shows the same, and it only ever takes away songs it placed
itself.

## How it goes

| Step | Who |
|---|---|
| `POST /api/radio` with a song, album, artist, playlist or genre, or [with nothing](#new-music-from-the-whole-taste), answers the first songs | The server plans |
| The app plays them like any mix (`play_context`) | The app |
| The queue now holds the planned songs, so the radio runs | The server notices |
| A song ends, the queue is edited, somebody is hidden: songs are added at the end | The server, in the background |
| A song is skipped or taken out, a control is turned, more or less of somebody is said: the open songs are chosen again | The server, in the background |
| Every device hears of the new queue as of any other edit | [Connect](CONNECT.md) |

- **Ten songs are shown. The next three stay**, whatever is skipped before them, and so does everything up to the last song
  [a person placed](#what-a-person-placed-stays). Only something hidden leaves at once.
  The apps write the later ones in softer letters. Why a song comes ("near …", "back again") is in its menu, so that the list stays plain.
- **A song played by itself goes on as a radio** around it, for every app: a context of one song that comes from no album,
  playlist, artist or loved songs. It plays at once; the others follow a moment later.
- When the queue ends and the user has `keep_playing` on, it goes on as a radio around its last songs.
- A radio that is stopped takes its coming songs out; the playing one stays.
- When too little is known around the start, the answer is a [mix](SHUFFLE.md#a-mix-around-something), which nothing steers.

## What a person placed stays

**The rule:** all songs up to the last one a person moved, or added themselves, stay as they are and where they are. The
radio chooses only among those behind it, and adds at the end.

| What | How |
|---|---|
| Who placed what | `Placed.moved` in the radio's row, written in the same transaction as the move (`radio::moved`). A song the radio didn't place is always the person's |
| Why all before it too | A song's place is told by its neighbours. One of them changed would move it, or take away what it was put beside |
| A move | Changes nothing but itself |
| A song heard to its end | Adds one at the end, and changes none |
| A skip, a song taken out | The open songs are chosen again, if there are any behind what was placed |
| New music that was found | Comes in among the open songs only while nothing in the queue was placed by a person; else at the end |
| Two devices | The mark is the server's, so it holds for all of them, and for members and guests alike |

**On the way there.** A list can change while a finger holds a song, or before the server heard of the move:

- **The screen stands still** while a song is held, and until the move is in the queue. The web keeps its rows, Android its lines.
- **A move is aimed again** at the queue as it is now (`queue_sync/aim.rs` for the apps, `player/aim.ts` for the web's own
  player), on every 409 too. If the song it was put beside is gone, the nearest one that was around it on the screen takes
  its part. If the moved song itself was replaced, it comes in again. One that plays by now stays.
- **It is given up only** when nothing that was around it is left, because another list plays, and that is said.
- A move made while the server was away is made when it is back, also if the queue changed meanwhile.

**Why (owner, 2026-12-26):** "my brother tried to move things in a radio, but it was constantly changing and at some point the
move would not be applied." Every move had the server choose all songs after the third again. The moved song was replaced
like any other, and its neighbours got new entries. The next move then named an entry that was gone, and was refused.

**Limitation:** a song that has to come in again beside one of the user's own queue goes to that queue's end: no edit puts
new songs in its middle.

## The next song

The rules are pure code in `chorus-domain/src/radio.rs`. For every artist around the start they multiply:

| What | Effect |
|---|---|
| Nearness to the last few artists, and to the start | Shared listeners decide who is near. So does a band's family: its people, and the other bands they play in. The start counts more at first and less with *How far it goes*. One who stands far from the start leads on less, so a step aside doesn't become the whole way |
| Genres in common | A family in common ("ska punk", "punk rock") with the start lifts; the further it goes, the more one in common with the artist before counts instead. Nothing in common with either nearly stops. Wide words such as "rock" join nobody |
| Language | Another one than the start's counts less, by the control |
| What it learned of the artist and their genres | Half as likely at worst, twice at best, see below |

The best song of each artist then counts by how well the user knows it, and its own
weight from [shuffle](SHUFFLE.md). One of the best ten artists is drawn at random. The draw depends only on the radio's
seed and the place in it, so choosing again changes nothing by itself. The radio keeps the artists it began around, so
changing or deleting the playlist it came from doesn't move it.

- **Another one each time:** the songs the last six radios began with weigh a fifth at the start of the next, and a
  fifth again for each further one of them that had the song (four at most). So two radios from one song, or from
  songs near each other, don't begin alike, also where little fits.
- **The start's artist comes back** after three to six other songs, at random; later when the radio may wander far.
- **A song comes once**, whatever its recordings: a live take, a remaster or an upload named "Artist · Song" isn't another song.
  Nor does one come that the listener added, or that the queue had before the radio went on from it.
- Of an artist with more than 40 songs here, the 40 most played are looked at, and of those never played others in every
  radio. The song it starts from is always among them.
- An artist rests for nine songs, the start's excepted. Where so few are around that nobody could come, they rest for
  less, but nobody plays twice in a row.
- By default about two songs of three are known. *How much is new* moves that. After
  some songs of only one kind, the other is due.
- The way opens slowly: in the first songs only the nearest are asked.

## What it learns

A play heard to 80 % is a yes (+0.5), one left before 35 % a no (-0.6), and between them half a no (-0.3), as is a song taken
out before it played. A loved song is a stronger yes (+1.5).

**Nothing it learns by itself makes an artist invisible or too common** (owner, 2026-12-26): together, artist and genres make
somebody at worst half as likely and at best twice. Only what a person sets by hand goes further.

| Of | From | Limits |
|---|---|---|
| An artist | All plays of the last 270 days, wherever they were played | Halved every 45 days; two plays a day count; never below -2 or above 2 |
| A genre | This radio only | Speaks after three different artists, and only against the rest of this radio, so somebody who skips half of everything has nothing against a genre |
| A song moved nearer in the queue | This radio only: +0.2 for its artist, "this could be good" | Until it has played: then only how it went counts. Once a song, by where it ended against where the radio had put it |
| A song moved further away | This radio only: -0.1 for its artist | The same. The songs that made room say nothing, nor do songs the listener added |

**A skip never hides anything.** Only *Never play this song again* and *Never play [artist] again* do, and both are taken back in
the same menu. The history's page **What it learned** (`GET /api/taste`) shows everything: the artists stand on one
field from less to more, the often played larger. Artists and genres can be set to more or less by hand (on the web an
artist is also pulled there) or forgotten, and what is hidden brought back. Every user learns for themselves.

<a id="outside-the-radio"></a>
### Outside the radio

What was heard, skipped and said by hand of an artist also counts in the mixes the server makes and in what Discover
suggests, gently:

- An artist weighs at most a third more or a quarter less; set to less by hand, a third less.
- Songs to try by an artist whose songs are mostly skipped come after the others.
- The page of what was learned leads from an artist to the plays behind it. A song left early is no play, so skips are
  only counted there.
- What an artist plays can be corrected by anyone who may edit the library ([Genres](GENRES.md)); radios follow at once.
- Nobody disappears because of skips. Only "Never play this song again" and "Never play [artist] again" do that, and both can
  be taken back.

## New music

When few unknown songs are left, the server looks for the best known song of up to six artists near the radio that it has
no song of, all at once. Only a sure match is taken. It is done in the background: the controls and the stop button don't
wait for it. The song streams, like any song [found](DISCOVERY.md) at a service.

## New music from the whole taste

Without an `item`, the radio starts from what the listener likes (`radio/taste.rs`):

1. The 120 strongest favourites are taken, as for [suggested artists](DISCOVERY.md#similar-taste), those of them the library has.
2. They are put in sides: a favourite near a stronger one on the map is of its side. Without the map each is a side.
3. One is drawn: a side first, then somebody of it. Stronger ones come more often, and every start draws anew.
   It was eight until 26 December 2026. Songs near eight unlike artists have nothing to do with each other: it sounded random.
4. The radio starts there and goes from song to song, with controls of its own: 90 for new music, 60 for how far it goes, any language.

The controls of other radios stay as they were. Somebody without a taste yet is told to play or love a few songs first
(409). An app older than this can't show such a radio's name and controls; its queue plays all the same.

## The map of music

The map says who is played by the same people. It is one SQLite file made outside chorus from public data and read only.

[Data files](DATA-FILES.md) tells how to make it and keep it new with one command. Its steps, which can also be run alone:

| Step | Reads | Needs |
|---|---|---|
| `listens` | ListenBrainz's public dump of listens | 0.5 GB of download a file, one kept at a time |
| `artists` | MusicBrainz's public dump of artists: names, genres by votes, languages by tags and country | 2 GB, streamed |
| `styles` | Discogs' public file of albums: the styles that at least a fifth of an artist's albums have, for the artists MusicBrainz links to one page there | 0.6 GB of download, deleted after reading |
| `build` | All of them | About 4 GB of memory for 60 files, and about two hours; `--listeners 40` leaves out little-known artists and takes minutes |

| Table | Holds |
|---|---|
| `artist` | Name, MusicBrainz id, genres (MusicBrainz's first, then up to five styles of Discogs), languages |
| `near` | Up to 80 neighbours of each artist and how near they are |
| `other_name` | The other names MusicBrainz lists for an artist, where they mean one artist only: "Hikaru Utada" for 宇多田ヒカル. Search hints aren't names. `music-map.py names` adds the table to a map made without it, and gives an artist whom the listens name by a joint credit their own name |
| `song` | Each artist's 12 best known songs. Subsonic's `getTopSongs` uses them too |

Two artists are near when more people play both than chance gives, measured by the songs they share and by the pattern
behind them. The bar is 2.5 times chance, or half of the way from chance to all there could be, whichever is lower:
whom two in five people play can't be shared 2.5 times as often as chance gives. **Why:** with one bar for all, Radiohead,
Queen and twelve other of the most played artists had nobody near them.

An artist needs eight listeners and a pair four in common, so no person can be told from the file. Nothing of
the server or its users goes in, and nothing about them leaves it.

Discover's [suggested artists](DISCOVERY.md#similar-taste) come from it too.

**Why Discogs' styles are added:** the rule that says whether two artists' genres go together told near artists from strangers
in 73 of 100 pairs with them and in 67 without. An artist without a genre at MusicBrainz went from 50, a guess, to 74.
If Discogs doesn't answer, the map is made without them.

**Without the map** the radio uses the similar artists ListenBrainz names for the library's artists
([Discovery](DISCOVERY.md) §11). It then finds no new songs by itself.

**An artist nobody knows:** when fewer than 20 of the library's artists are around the start, with or without the map,
two more ways fill it up. One is the artists the listener played within twenty minutes of it, at two times or more. The
other is the artists whose songs have the same genres; a rare genre counts more than a common one.

**A song that only streams, and nobody near its artist:** the radio plays the artist's own songs, from the library and
from the streaming services. When there are none either, the server answers 404 and the apps say that no other music like
it was found.

## Where it is kept

| Table | Holds |
|---|---|
| `radio` | The user's radio: the start, the controls, the songs it placed |
| `artist_say`, `genre_say` | What the user set by hand |
| `exclusion` | What never plays unless it is picked |

How well radios do is measured, by known and new songs, place and *How far it goes*:
[Where a play came from](SCROBBLES.md#where-a-play-came-from).

## Limitations

- How a song sounds plays no part: see [what was tried](TASTE-MODEL.md#what-sound-tells).
- A radio learns from plays by the app's clock. One up to a day behind the server's still counts; further back it doesn't.
- Artists that few people of the public data play have few neighbours.
