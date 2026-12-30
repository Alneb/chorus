# Scrobbles

How chorus counts listens, links them to songs, and passes them on to ListenBrainz, Last.fm and compatible servers. The
first part is for users who connect their scrobblers; the rest is for developers. The decision behind it is
[ADR 0005](../adr/0005-scrobble-hub.md).

chorus is the hub: every app reports to it, chorus keeps the listen, and forwards it to the accounts each person has
connected.

## Connecting an app

Create a device of the kind `scrobbler` for each app, in the web app or with
`chorusd device add --user alice --name "Pano Scrobbler" --kind scrobbler`. Its key can scrobble, and read back
its user's listens, loves and statistics.

| App | Settings |
|---|---|
| Pano Scrobbler | A custom ListenBrainz server with the API URL `https://music.example.org/` and the key as token |
| Web Scrobbler | A ListenBrainz API URL of `https://music.example.org/1/submit-listens`, the key as token |
| multi-scrobbler | A ListenBrainz client with that URL, the key as token, and your chorus user name |
| Apps that only know Last.fm | API URL `https://music.example.org/2.0/`, your chorus user name, the key as password |
| OpenSubsonic and Jellyfin apps | Nothing to set up; turn on scrobbling to the server |

Turn off direct scrobbling to Last.fm or ListenBrainz in the app. Otherwise each play reaches them twice.

## Plays and listens

chorus keeps two things:

- **Play events** are what a player reports: started, paused, resumed, seeked, ended. They are kept as they came.
- **Listens** are what counts. chorus derives them from its own apps' events, or takes them from scrobblers that have
  counted already.

### Where a play came from

So that a radio or a suggestion can be judged by how its songs went, the server keeps with a play what put it on [G-482].
Apps send nothing for it: the server looks at the user's queue, radio and songs to try when the first event arrives.

| Origin | When |
|---|---|
| `hand` | One song played by itself, or queued |
| `list` | An album, a playlist or another list, in its order |
| `shuffle` | A shuffled list, the whole library, or a mix the server made |
| `radio` | A song the radio placed, with how well the user knew it, which one of the run it was and how far the radio went |
| `suggestion` | One of the day's songs to try, from a list without a name |
| none | The queue doesn't tell: an app with a queue of its own, an older play, or one of a list that is gone |

A song a radio goes on from by itself is `hand`. The first song of a radio that somebody started is the radio's. An app
that was offline sends its plays late: those are looked up only in what the queue has played.

`chorusd play-origins [--user <name>] [--days 90]` prints, for each user and origin, the plays, the share heard (80 % or
more) and the share left early (before 35 %), and for the radio the same for known and new songs, by the place in the run
and by *How far it goes*. Every share has its margin: about ±10 points at 100 judged plays, ±5 at 400. It names no song
and no artist.

Not told apart: the most played songs of a month count as `shuffle`, a list made of songs that share a genre (where a
radio finds nothing) as `list`, and an album or an artist opened from Discover as `list`.

### What counts as a listen

A song counts when it is longer than 30 seconds and at least half of it, or 4 minutes, was heard. If the length is not
known, 4 minutes are needed.

- **Heard time is measured, not claimed.** Between two events it is the distance played, but never more than the time that
  passed, with 2 seconds of tolerance. Pauses and skipped parts add nothing.
- **A loop counts each time round**, up to 20 listens for one play.
- **A song that moves between devices is one play.** If another device goes on within 10 seconds of where the first
  stopped, at most a day later, their heard time is added up.
- **Events may arrive late or twice.** They are ordered by the client's counter and not by its clock, and a repeated event
  is ignored. A play is judged again with each batch, and only new listens are added.
- A play that was skipped before it counts is no listen. Statistics list such plays as skipped.

The rules are `chorus_domain::listen`. A play holds at most 1,000 events, and a request 10,000.

### What a listen holds

A listen keeps its text as submitted: artist and title, and where known the album, length, track number, MusicBrainz ids,
ISRC, client, and the page and service it was heard at. The text never changes, so a link to a song can always be made
again.

| Origin | Meaning |
|---|---|
| `played` | chorus counted it |
| `external` | A scrobbler or an OpenSubsonic app counted it |
| `imported` | It came from an export file ([Services and imports](SINKS-IMPORTS.md#imports)) |

## Ingress

| Endpoint | For |
|---|---|
| `POST /api/plays` | chorus's own apps: play events. Needs a device key, or a browser session |
| `GET /api/listens` | One's listens, newest first; `q` searches them |
| `/1/` | [ListenBrainz's API](#listenbrainzs-api): submitting listens, and reading back one's own |
| `/2.0/` | Last.fm clients: `auth.getMobileSession`, `track.scrobble`, `track.updateNowPlaying`, `track.love`, `track.unlove` |
| `/rest/scrobble`, `/rest/reportPlayback` | [OpenSubsonic](SUBSONIC.md) apps |
| `/jellyfin/Sessions/Playing` | [Jellyfin](JELLYFIN.md) apps |

| Rule | Value |
|---|---|
| Listens in one request | 1,000 (ListenBrainz API), 50 (Last.fm API) |
| Size of a listen | 10,240 bytes; 1,000 characters for each text |
| Time | From October 2002 to one day ahead |

- A credential is a device key with the `scrobble` scope. It is ListenBrainz's token, and Last.fm's password and session
  key. `api_sig` is accepted but not checked, because chorus cannot know a client's shared secret.
- chorus is lenient where clients differ: numbers may be strings, and an unreadable MusicBrainz id is dropped while the
  listen is kept. A request with one invalid listen is refused as a whole, as ListenBrainz does.
- "Now playing" is kept in memory for 10 minutes and passed on, but never stored.

## ListenBrainz's API

`chorus-lb` answers ListenBrainz's documented API under `/1/`, so its clients can read a history as well as add to it.

- **A key reads only its own user.** ListenBrainz shows everybody's listens; chorus answers another name with 404.
- **Scopes** are those of chorus's own API. A scrobbler's key reads and changes listens and loves. Playlists need the
  `playlists` scope, and metadata and fresh releases the `library` scope; without it the answer is 403.
- **Ids.** Each listen and love comes with the MusicBrainz ids of the song it is linked to. A client gets its covers with
  them, from the Cover Art Archive: an album MusicBrainz doesn't know has none.
- **Statistics are counted when asked**, from the listens linked to the library, with days in UTC. A time without listens
  gives empty lists, where ListenBrainz answers 204.
- **Nothing is made up.** What chorus doesn't know is `null`, left out, or ListenBrainz's own answer for "nothing yet".
  What it doesn't do answers 501, in ListenBrainz's error shape, with the reason.

| Endpoint | Answer |
|---|---|
| **Listens** | |
| `POST submit-listens`, `GET validate-token`, `POST delete-listen` | Answered |
| `GET user/{u}/listens`, `/listen-count`, `/playing-now` | Answered |
| `POST playing-now/delete` | Answered |
| `GET latest-import` | Always 0: chorus's own imports know what they have |
| `POST latest-import` | Not offered, for the same reason |
| `GET search/users/` | Only oneself |
| `GET user/{u}/services` | The connected accounts listens are sent on to |
| `GET user/{u}/similar-users`, `/similar-to/{other}` | Empty, 204: people aren't compared |
| **Loves** | |
| `POST feedback/recording-feedback`, `GET feedback/user/{u}/get-feedback` | Answered |
| `GET`, `POST feedback/user/{u}/get-feedback-for-recordings` | Answered |
| `GET feedback/recording/{id}/get-feedback`, `/get-feedback-mbid` | Only one's own feedback |
| `POST feedback/import` | Not offered: chorus has its own import |
| **Statistics of a user**, `GET stats/user/{u}/…` | |
| `artists`, `releases`, `release-groups`, `recordings` | Answered |
| `listening-activity`, `daily-activity`, `era-activity`, `genre-activity` | Answered |
| `artist-activity`, `artist-evolution-activity` | Answered, for the 50 most played artists |
| `artist-map` | 204: chorus doesn't know where artists are from |
| `year-in-music`, `year-in-music/{year}` | What chorus can count. Without the map, similar users and ListenBrainz's playlists |
| `year-in-music/legacy/{year}` | Not offered: an old shape of the same |
| **Statistics of everybody** | |
| `GET stats/sitewide/…`, `GET stats/artist/{id}/listeners`, `GET stats/release-group/{id}/listeners` | 204: they would tell of the few others here |
| `POST popularity/…` | Counts of `null` |
| `GET popularity/top-recordings-for-artist/{id}`, `/top-release-groups-for-artist/{id}` | Empty |
| **Metadata** | |
| `GET`, `POST metadata/recording/`; `GET metadata/release_group/`, `/artist/` | What the library has, without relations, countries, years of artists and votes on tags |
| `GET`, `POST metadata/lookup/` | The library's song, if it is sure and has a MusicBrainz id |
| `POST metadata/submit_manual_mapping/`, `GET metadata/get_manual_mapping/` | A [link](#links) made by hand, to a song of the library |
| **Playlists** | |
| `GET user/{u}/playlists`, `/createdfor`, `/recommendations`, `/collaborator`, `/search` | Answered. "Created for" are those chorus makes or follows |
| `GET user/{u}/playlists/tags` | Empty: chorus's playlists have no tags |
| `GET playlist/search` | Among one's own and those shared with one |
| `GET playlist/{id}`, `/xspf` | Answered |
| `POST playlist/create`, `playlist/edit/{id}` | Title and songs. A playlist stays private, and is shared in chorus |
| `POST playlist/{id}/item/add`, `/item/add/{offset}`, `/item/move`, `/item/delete`, `/delete`, `/copy` | Answered. Edits can be undone, and a deleted playlist brought back, in chorus |
| `POST playlist/{id}/tags`, `DELETE playlist/{id}/tags/{tag}` | Not offered: no tags |
| `GET playlist/import/{service}`, `/import/musicbrainz/collections`, `playlist/{spotify, apple_music, soundcloud}/{id}/tracks` | Not offered: chorus has its own import |
| `POST playlist/{id}/export/{service}`, `playlist/export-jspf/{service}` | Not offered: chorus sends no playlist to those services |
| **Finding music** | |
| `GET user/{u}/fresh_releases` | The new and announced releases chorus found of one's artists |
| `GET explore/fresh-releases/` | Not offered: chorus keeps only those of one's own artists |
| `GET cf/recommendation/user/{u}/recording` | 204: none are calculated |
| `GET recommendation/feedback/user/{u}`, `/recordings` | Empty |
| `POST recommendation/feedback/submit`, `/delete` | Not offered: there is nothing to rate |
| `GET explore/lb-radio`, `lb-radio/tags`, `lb-radio/artist/{id}` | Not offered: chorus's radios are in its own API |
| `GET explore/color/{color}` | Not offered: covers aren't sorted by colour |
| **People** | |
| `GET user/{u}/followers`, `/following` | Empty: nobody follows anybody |
| `POST user/{u}/follow`, `/unfollow` | Not offered |
| `GET user/{u}/feed/events`, `/listens/following`, `/listens/similar` | Empty: there is no timeline |
| `GET user/{u}/feed/events/{id}` | 404 |
| `POST user/{u}/feed/events/delete`, `/hide`, `/unhide` | Not offered |
| `POST user/{u}/timeline-event/create/…` | Not offered |
| `GET {u}/pins`, `/pins/following`, `/pins/current` | Empty: there are no pins |
| `GET pin/{id}`, `POST pin/unpin`, `pin/delete/{id}`, `pin/update/{id}` | 404 |
| `POST pin` | Not offered |
| **The rest** | |
| `GET status/service-status`, `status/playlist-status` | Nothing waits, and there are no playlists of ListenBrainz's |
| `GET status/get-dump-info` | 404: there are no dumps |
| `POST settings/…` | Not offered: chorus has its own settings |
| `art/…` | Not offered: chorus draws no pictures of statistics |
| `GET donors/…` | Not offered |

"Not offered" is 501.

## Dedup

Two listens are one if they are of the same thing and close in time.

**The same thing** means the same text, the same artist and title without the album, or a link to the same song. Two sources whose
listens began within 30 seconds of each other may also differ in what stands behind the title ("- 2015 Remaster") and in
the artists they credit. **Close** means:

- within 30 seconds, whoever sent them; or
- less than one song length apart, when they came from different sources. Some scrobblers stamp the start of a song and
  others its end. When nobody says how long the song is, the library's length counts, or how long it was heard, or else
  five minutes.

The check runs inside the write transaction. Submitting again answers with the listen that is there, so a client may
always resend. A listen that was deleted is not added again when a late client repeats it.

## Links

A listen does not point at a song. Its text does: a link joins one person's text (artist, title, album) to a song in the
library. Correcting one link therefore corrects every listen with that text.

### Linking

chorus tries these in order, and stops at the first sure answer:

| Method | How | Confidence |
|---|---|---|
| `manual` | A person chose it. Never replaced | 1.0 |
| `library` | The library's own song was played | 1.0 |
| `mbid` | The submitted MusicBrainz id is in the library | 0.99 |
| `isrc` | The submitted ISRC is on exactly one song | 0.95 |
| `shared` | Everybody else here who linked this text by hand chose this song | 0.94 |
| `acoustid` | The audio's fingerprint matches | 0.93 |
| `provider` | It is a song at a stream provider | 0.9 |
| `library_text` | Artist and title are those of exactly one song | 0.8 |
| `musicbrainz` | MusicBrainz found it, and the library has it | 0.9 × the score |

A stronger method replaces a weaker one. The order above decides, not the number. A text that fits several songs stays
unlinked: no answer is better than a wrong one. After a scan the unlinked texts are tried again if the library
changed since they were last tried, whether by the scan, a download or an edit.

**An id can name another version.** Some clients send the studio song's id with its live take. When the library has a song
of the submitted artist and title that is as long as the listen says (within 2 s), and the id's song is more than 5 s off,
the named song is meant. Links made before are looked at again after a scan that changed the library.

**A found song has to be the one heard.** A song found at a stream service is let go, and the text looked up again, when
its own title says another version than the text (a slowed upload, a remix, a cover, a concert) and it isn't as long as
the listen says, or when the two titles share only their end ("Tide - Live" and "Moss and Stone - Live"). The rules under
[Doubtful links](#doubtful-links) let go of a link found by names in the library or by MusicBrainz too.

### Doubtful links

A link that scores below 0.9 is doubtful. `chorus_domain::stream_match::heard` reads the names, the album and the length
of both sides once more, and only what they leave open is asked about.

**The same song, so nobody is asked:** the title is the same but for decorations, the take is the same, and one of these
says who plays it.

- The artist is the same: a guest, a composer before the title ("J. S. Bach: …"), a name known in another script.
- The channel is called after the game or film the album is the music of ("Star Quest OST" for the composer). A one-word
  name, which may be a band's, also needs the length, and the title has to match to the last word.
- The upload's title names the artist or the work beside the song ("Ana Ruiz: Tide"). Covers are called so too, so the
  length has to agree within 3 s, or the words for the take ("Kite Remix").
- A track's number stood in the artist's place ("05").

Artist and title may be the wrong way round, as in an upload that was read so.

**Another song or take, so the link goes** when it was found by names:

- The lengths are more than 30 s apart.
- One is a concert and the other isn't, by title or album. When the two albums differ only by the word "Live", it is asked.
- The takes differ: acoustic and plain, "Kite Remix" and "Moth Remix", concerts at two places. "2011 Mix" and
  "Remastered 2011" are one take; so are mono and plain on one album. A single version is asked about.
- The titles differ in their numbers only: "Phase 1" and "Phase 2".

Except for the first rule, lengths within 3 s speak against letting go, and it is asked. A link by an id the scrobbler sent
is never let go of, only asked about.

The same rules stand before every new link by names, so a link that was let go doesn't come back. Stored links are judged
again at every start and after a scan that changed the library. The texts let go of are looked up with the others, a few an
hour. No service is asked in order to judge.

### Links shared between people

A link made by hand serves everybody on the server who heard the same text (artist, title and album).

- **Only what people agree on.** When two chose different songs for a text, nobody else gets either.
- **It follows.** Correcting or removing a link by hand changes the shared ones at once, with the loves made through them.
- **It is not one's own choice.** An id that came with the listen, or one's own link, stands before it. A text one keeps
  unlinked stays so. A shared link that reads wrongly shows among one's doubtful links.
- **It names nobody.** The reason says only that the names were linked by hand on this server.

### Matching

For texts the library cannot link, a background task asks MusicBrainz: by id, by ISRC, then by a search. The answers are
scored by `chorus_domain::matching`.

| Part | Weight | Compared by |
|---|---|---|
| Title | 0.45 | Edit distance, against every known title |
| Artist | 0.30 | Edit distance |
| Length | 0.15 | Full marks within 3 s, then falling |
| Album | 0.10 | Edit distance, against every album |

A part missing on either side is left out. Case, accents and punctuation are ignored.

- **A match is accepted** from 0.85, if artist and title differ by at most 5 edits each.
- **Decorations** such as "(Remastered)" or "feat." are cut off when nothing else fits. Such a match also needs a length
  within 3 seconds, or the same title on the same album.
- **A length more than 30 seconds off** rules a match out, whatever the names say, and so does a concert against a studio
  recording.
- **A submitted MusicBrainz id is not trusted blindly.** If its names score below 0.6 against the text, the text is searched
  instead.

| Option | Default | Meaning |
|---|---|---|
| `--musicbrainz` | `true` | Ask MusicBrainz at all. It sends artists, titles and ISRCs |
| `--musicbrainz-url` | musicbrainz.org | Another server |
| `--musicbrainz-contact` | the project's address | The contact named in the User-Agent |
| `--musicbrainz-interval-ms` | `1000` | Time between requests; never less for musicbrainz.org |
| `--musicbrainz-sweep-secs` | `600` | Time between passes |

Answers are kept once for everyone. "Not found" is asked again after a day, then at doubling intervals of up to 32 days. A
failure is never kept as an answer. If MusicBrainz asks to wait more than a minute, the pass stops and goes on later.
Texts that need a search are searched for ten at a time ([METADATA](METADATA.md) §9.1).

### Texts not in the library

A listen may be of a song that is not here as a file. A background task looks such texts up at the stream providers,
12 an hour at most: what was played in the last year first, and of that the most played. A song that is loved by its text only (Last.fm's loves, brought over) and was never
listened to is looked up too, before the others and in half of a pass at most. The love goes to the song that is found.

- **A sure result** gets its place in the library as a streamed song, and the text is linked. A song no search is sure of is
  looked for on the album the listen names: it must have the same title there, or the same place, and the same length.
- **Without one, the best guess is kept.** The history shows it with a question mark and can play it. A guess is not a
  link: statistics and services ignore it until a person confirms it.
- A text is looked up again after two months, or after a day when a provider did not answer.

`POST /api/listens/links/{key}/find` does this at once for one text.

### Link management

| Route (scope `scrobble`) | `chorusd` | What it does |
|---|---|---|
| `GET /api/listens/unlinked` | `listens unlinked` | Texts without a song, most played first, and how far the search is |
| `GET /api/listens/suspicious?below` | `listens suspicious` | Automatic links whose text scores below 0.9, worst first. Left out are those the names, the album and the length settle ([Doubtful links](#doubtful-links)) |
| `PUT /api/listens/links/{key}` | `listens link` | Links a text by hand. Linking it to the song it has confirms the link |
| `DELETE /api/listens/links/{key}?keep` | `listens unlink` | Removes a link. Unless `keep=false`, no automatic method links the text again |
| `POST /api/listens/resolve` | `listens resolve` | Tries all unlinked texts now |

Loves made through that text follow its link, and ListenBrainz is told. Listens that were already forwarded are not sent
again: the services received the text, which has not changed.

## Outbox

Each listen waits in an outbox, once per account, until the service has taken it.

| State | Meaning |
|---|---|
| `pending` | Waiting, or to be tried again |
| `sent` | The service accepted it. Final |
| `failed` | The service refused it for good; the reason is kept |
| `held` | The service refused the credential. Waiting for a new one |

| Answer of the service | What happens |
|---|---|
| Down, slow or unreadable | Tried again after 30 s, then at doubling intervals of up to 6 h. It never gives up |
| Too many requests | Nothing goes to that account until the time it gave |
| Bad data | `failed` |
| Bad credential | `held`, for the whole account. Nothing more is sent until the person acts |

- **Nothing is sent twice.** The acknowledgement is stored in the same transaction as the state. After a crash between the
  service's answer and the commit, a listen is sent again; the services treat an identical one as the same.
- **When:** as soon as a listen is stored, and every `outbox_interval_secs` ([Settings](SETTINGS.md#server-settings)).
- **Which:** listens stored while the account is on. Imported ones only when the import asks for it, and never to the
  service they came from. `backfill_since` also sends earlier ones when an account is connected.
- "Now playing" is sent once per song and never queued.

## Sink accounts

A person may connect any number of accounts, each a protocol at an address:

| Protocol | Servers |
|---|---|
| `listenbrainz` | listenbrainz.org, or a self-hosted ListenBrainz, Koito or Maloja |
| `lastfm` | last.fm, Libre.fm |

```sh
chorusd sink lb set alice --token-stdin                     # asks the service before it stores the token
chorusd sink lastfm link alice                              # prints a page to approve
chorusd sink list
chorusd sink disable alice lastfm
```

The API is in [Accounts and administration](API-ADMIN.md#sinks).

- **Credentials are sealed** in the database with a key derived from the server key, and bound to the person, protocol and
  address. A copy of the database alone does not reveal them. If the server key is lost, they must be entered again.
- **An account that is switched off** keeps its queue. Removing it drops the queue; the listens stay in chorus. Accounts
  of a disabled person send nothing.
- **A refused credential** shows as an alert in the person's apps. A new token, or switching the account on again, releases
  what was held.

### The Last.fm API account

Last.fm also wants an API account for the server itself, a key and a shared secret from last.fm/api/account/create. An
administrator enters it under Server → Settings, or gives `--lastfm-api-key` (or `--lastfm-api-key-file`) and
`--lastfm-secret-file`. The options win over the stored one. Without it, deliveries to Last.fm wait.

If Last.fm refuses this API account, nobody's own account is blamed: deliveries to Last.fm pause, one tries again every
hour, and administrators get an alert. Keys of accounts without Last.fm Pro cannot send loves
([details](SINKS-IMPORTS.md#lastfm-without-pro)).

## Likes and deletes

### Likes

A song can be loved or hated, or neither.

| | ListenBrainz | Last.fm |
|---|---|---|
| Love | Feedback `1` | `track.love` |
| Hate | Feedback `-1` | `track.unlove`; it has no hate |
| Neither | Feedback `0` | `track.unlove` |

- **A like is about a song**, or about a text when the library does not know the song. It is linked when the song arrives.
- **ListenBrainz needs an id:** the song's MusicBrainz id, or ListenBrainz's own id of the listen. A like without either
  stays in chorus and is sent as soon as an id is known.
- **Ratings decide feelings:** five stars are a love, one star is a hate, and two to four clear both. Removing the rating
  leaves the feeling.
- **Several changes while a service is down** become one request with the last wish. Setting the same feeling again sends
  nothing.
- Stars on albums and artists stay in chorus; the services have none.

Loves reach every account that is on.

### Deletes

`DELETE /api/listens/{id}` removes a listen here at once.

- **ListenBrainz** is asked to delete it, if it had it. That needs ListenBrainz's own id, which chorus reads back first. If
  it does not list the listen yet, chorus tries again for a day.
- **Last.fm** has no way to delete a listen. The answer names it in `kept_at`.

## Limitations

- The old Audioscrobbler 1.2 protocol and Last.fm's browser sign-in for clients are not served [G-047].
