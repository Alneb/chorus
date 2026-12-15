# Identifying songs and albums: fewer questions, better ones, and a backlog that ends

The owner's notes ([feedback](memory/feedback/owner-2026-12-14-web.md)): about 3,000 songs stayed
"being identified" for days; Tidy up asked 219 questions, most of them obvious, in words nobody
understands; a concert recording was shown as the studio take; one album listed a song twice. Prior
art: [research/21](research/21-identification-and-matching.md).

## 1. Why the backlog never ended

Found in the code (not measured on the server):

1. **The number was the wrong number.** It counted every text without a song, so those already looked
   for and not found, or with only a guess, stayed "being identified" for good.
2. **MusicBrainz was asked about 100 texts every ten minutes**, oldest first, though one a second is
   allowed. A pass now goes on while it has something to ask, the most played first.
3. **Texts were looked up at the streaming services before MusicBrainz gave their length**, came out
   unsure, and were looked up again. Those MusicBrainz has answered about go first.
4. **"Not found" was kept for two weeks when only some services had answered**, and so was a look-up
   that broke off. Both are `failed` now and tried again after a day.

Each text has a state (`TextState`): waiting, best guess, not found, trying again, left out, or
linked. It is worked out in one place (`TextState::unlinked`) from what is stored, so there was nothing
to migrate. `GET /api/listens/unlinked` counts each and filters by it.

## 2. When two recordings are one (`rules-v2`)

`chorus_domain::identity` says the order of the rules. New, each with its real case as a test:

| Rule | Case |
|---|---|
| On one album, where one of the two has **no track number**, within 5 s: the same song. Two numbered tracks stay two. The numbered one's place is kept | *Still Fools*: "Lord of Light" streamed (5:33, no number) beside track 1 (5:32) |
| One is only on **compilations**: merged within 2 s though the ISRCs differ, within 5 s when they don't | "The House of the Rising Sun" on two compilations, 3.1 s apart |
| One is only on **live albums** and the other isn't: never merged by name and length, even where a compilation or a remaster would explain differing ISRCs. Within 2 s it is asked, between 2 and 5 s they are two (asked when the other's album isn't known) | "Red" in concert beside the studio one |
| Anything else between 2 and 5 s is still asked | "Nights" 5:00 and 4:55 |

A stream is judged with the album its service names, so it joins that album's song instead of making a
second row. What an album is comes from MusicBrainz's types, its credit ("Various Artists") or its
title ("Greatest Hits", "Lo mejor de …").

**Albums against MusicBrainz:** the title, the artist and every song agreeing is an answer, even for one
song. One song on an album of another name is no question at all. "- Single" and "EP" after a title are
not part of it.

**Listens and streams:** how often something is played no longer counts. A listen of a concert isn't
linked to the studio take (*The Court of the Crimson King*, 6:57 and 7:14: the old score was 0.86 where
0.85 was enough).

**Old questions go away by themselves.** A scan closes the open ones the rules no longer ask (they come
back if the facts turn doubtful again; what a person answered doesn't, and a pair that wasn't judged
because too many songs share its title stays open), and
album questions from an older rule set are put to MusicBrainz again first.

## 3. Tidy up

Questions that are alike stand together under a plain sentence, with one answer for all of them. Each
shows both sides with picture, artist, album, year, length and a play button. Answers: yes, no, not now
(until the page is opened again); keys Y, N, L, 1, 2 and the arrows. A yes can be taken back;
a no can't yet, so a no to a whole group has to be pressed twice [G-441]. "Is your album this one?" is decided by the same two calls as every other question
(`POST /api/reviews/{id}`, `/api/reviews/batch`), so every client has it.

## 4. Open

- **The server's backlog has to be looked at after the update**: `chorusd listens unlinked` prints how
  many texts are in each state. If "trying again" stays high, a service is failing.
- A picture that couldn't be fetched just now is answered as "no picture", and browsers keep that for an
  hour. The Cover Art Archive has the covers of the three albums the owner saw without one [G-440].
- The catalogue file's rows are read the most popular first; that only decides between rows the rules
  call the same recording.

_Written in [session-020](memory/sessions/session-020-2026-12-14.md) — 2026-12-15._
