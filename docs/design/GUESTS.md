# Guest accounts

What a guest account can do, what it never learns, and how the server enforces it. It is for administrators who want to
let somebody listen without sharing their library, and for developers who add an operation.

A guest is an account on the same server that searches the stream providers, plays songs, and keeps playlists, loves, a
queue and a history of its own. It does not see the library, writes no file to the server and takes none from it.

## Making someone a guest

| Way | How |
|---|---|
| By hand | On the Server page under People, with `chorusd user guest <name>`, or `PUT /api/admin/users/{user}/guest` |
| By a group at the sign-in service | `--oidc-guest-group` (`CHORUS_OIDC_GUEST_GROUP`) |
| By a group the proxy names | `--proxy-guest-group` (`CHORUS_PROXY_GUEST_GROUP`) |

With a guest group set, a person in none of the groups starts as a guest, and `--oidc-member-group` or
`--proxy-member-group` names those who share the library. Administrator wins over guest, and guest over member. The rules
are in [Authentication](AUTH.md#groups).

- A guest is never an administrator or a curator.
- A guest who becomes a member keeps their playlists, loves and history. The albums they saved are looked for in the
  background and then are among their loved albums, usually within minutes.
- A member who becomes a guest starts with an empty queue. Their playlists and loves keep the library's songs, unseen,
  until they are a member again. Music kept on their devices is deleted the next time a device reaches the server.

`GET /api/me` answers `"standing": "guest"`.

## What is open

Every operation is refused to guests with `403` unless it is opened for them.

| Area | What a guest gets |
|---|---|
| Account | Their profile, settings, password, devices, pairing |
| Finding | Search, albums and artists at the stream providers, without any mark that the server has them |
| Playing | Streams, covers, lyrics. Those of a file on the server are shown without a word of where they are from |
| Their library | Albums they saved, under the provider's names, the songs they love and the artists of both |
| Their own things | Playlists and folders, deleted playlists for 30 days, loves, history, the queue and past queues |
| [Radio](RADIO.md) | A radio from a song or a playlist, made of songs they reached; new ones are found for them. What it learned, and "Don't play this again" |
| Connect | Remote control between their own devices |
| Live updates | Changes to their own playlists, loves, listens, queue, devices and settings |

**Closed:** the library's lists, search, statistics and genres; the start page of Discover, which is made from the
library; song pages, stars and ratings; shared playlists; listening statistics and scrobble accounts;
downloads and archives; curation and administration; and OpenSubsonic apps.

In code, a handler takes `Authed<Scope>` and is thereby closed, or `Open<Scope>` and is told which kind of account asks. A
new operation is closed until someone opens it. The test `crates/chorus-api/tests/it/guests.rs` walks the OpenAPI document
as a guest and compares what answers with the list of open operations.

## What a guest is not told

Songs are shared rows: a song a guest streams may be one the library has. Two rules keep that from showing.

1. **Songs by id.** A guest may ask only about songs they reached themselves, through a search or an album at a provider.
   Any other id answers `404`, in the same words as one that does not exist, and also when it was merged into another.
   The songs reached are kept in the table `guest_song`.
2. **What a song says of itself.** To a guest every song is a provider's stream. Title, artist, length and cover are those
   of the provider, not the library's corrected ones. No answer names a file, a folder, an origin, a quality or an album
   of the library.

## The library's files

When the library has a file of a song the guest found, the guest hears that file, but only as a stream that looks like the
provider's:

- **Only a song they reached**, and only a file whose length differs by at most 2 seconds from the one they were shown.
  Songs over 15 minutes come from the provider.
- **Never the file itself.** It is converted to Opus, without tags, pictures or chapters, and plays while it is being
  converted. The result is kept in the cache of converted songs.
- **No date and no version** in the headers of a file or a stream, and `no-store`, so that a browser keeps no copy.
- If the file cannot be read, the provider's stream plays.

No page and no app shows where a song came from. Somebody who examines the traffic with tools can still find signs that a
song was already on the server, such as the date in its id or the format its sound arrives in.

## No downloads

- **On the server**, originals, chosen copies, archives and download requests are refused.
- **In the apps**, nothing is kept on a guest's device: neither songs they would choose to keep nor the ones played last.
  The app asks what kind of account it has before it stores anything. Without a connection, a guest's app plays nothing.
- The player still reads ahead in the current and the next song, because that is part of playing.

Nobody can prevent a person from recording what they hear. These rules keep the apps from doing it. Invite people you
trust.

## What it costs

A guest's streams pass through the server, and each new song is a question to the provider from the server's address. Too
many of them make a provider refuse the server.

- A guest can open 60 songs an hour that they never opened before. Beyond that the answer is `409`. Songs they opened
  before do not count.
- A song the library has as a file asks the provider nothing; it is converted once.
- The apps ask YouTube themselves where that works ([Lookups from clients](CLIENT-LOOKUPS.md)). A browser cannot.

## The pages

The web, desktop and Android apps show a guest Home, Search, their library, Playlists, Loved, History, the player and
Settings. They open on Home, which is everybody's Home made only of the guest's own things: what they played last, their
songs of the month and their week, their playlists, the albums they saved, and a radio that goes on from their last song. Before anything is typed, Search on the web shows what
they played last and their playlists. Menus leave out everything the server would refuse, and an artist's name leads to
the artist's page at the providers. A radio starts from a song or a playlist, and
the history has the page of what it learned.

## Limitations

- On the phone, a guest's Home, Search, Library, Settings and playing a playlist of theirs are tested on an emulator. The desktop
  app with a guest's account isn't tested [G-442].
