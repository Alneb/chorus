//! The client core for the Kotlin app (docs/design/ANDROID.md). Kotlin draws and asks; everything else is
//! here or below: the mirror, the player, Connect, what is kept offline.
//!
//! * [`app`]: the object Kotlin holds: sign-in, the lists, the player's controls;
//! * [`views`]: what the screens draw, and the [`views::Listener`] that tells them of news;
//! * [`shelf`]: the library in memory, in the orders the screens show;
//! * [`browse`]: the lists' orders and letters;
//! * [`live`]: one login's running session and its followers;
//! * [`steer`]: the controls, for this phone or the device that plays;
//! * [`now`]: what plays, for Android's media session;
//! * [`heard`]: the home screen, the history and its statistics;
//! * [`imports`]: a listening history from another service's files;
//! * [`kept`]: the music kept on this phone, and what still arrives;
//! * [`fetched`]: what the server downloads for its library;
//! * [`uploaded`]: this phone's own music, sent into the library;
//! * [`marks`]: hate, stars, starred albums and artists, kept out of shuffle;
//! * [`beyond`]: what the library doesn't hold: Discover, whole albums and artists, the stream providers;
//! * [`discography`]: an artist's albums, here and elsewhere, as one list;
//! * [`listed`]: playing a list whose songs may not be here;
//! * [`car`]: what a car or the lock screen looks through and starts;
//! * [`page_link`]: the address of a page on the server;
//! * [`past`]: the queues left before, to go back to;
//! * [`copies`]: which file plays when a song has several;
//! * [`playlists`]: playlists made and changed, [`orders`] the order each is looked at in;
//! * [`listenbrainz`]: a playlist kept at ListenBrainz, or followed from there;
//! * [`bandcamp`]: what was bought there, and bringing it here;
//! * [`wanted`]: the music to get, and who is followed;
//! * [`words`]: a song's words, line by line;
//! * [`sign_in`]: the stored login, and a new one.

pub mod app;
mod bandcamp;
mod beyond;
mod browse;
mod car;
mod copies;
mod correct;
mod detail;
mod discography;
mod discogs;
mod fetched;
mod folders;
mod groups;
mod heard;
mod holes;
mod imports;
mod kept;
mod latest;
mod listed;
mod listen;
mod listenbrainz;
mod lists;
mod live;
mod marks;
mod mine;
mod orders;
mod page_link;
mod past;
mod playlists;
mod radio;
mod rest;
mod shelf;
mod sign_in;
mod smart;
mod sound;
mod steer;
mod taste_map;
mod took_part;
mod uploaded;
pub mod views;
#[cfg(target_os = "android")]
mod vm;
mod wanted;
mod which_song;
mod who;
mod words;

uniffi::setup_scaffolding!("chorus");
