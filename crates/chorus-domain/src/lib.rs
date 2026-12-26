//! chorus-domain: the pure core of chorus. Types and rules only: no IO, no async, no database.
//!
//! The design goal is the house rule **make invalid states unrepresentable**: every invariant
//! that can be carried by a type is carried by one, so forgetting it is a compile error rather
//! than a bug report. The table in `docs/ARCHITECTURE.md` §"Type architecture" maps each module
//! here to the mistake it makes impossible. In short:
//!
//! | Module | Makes impossible |
//! |---|---|
//! | [`id`] | passing a release id where a recording id is expected; an artist MBID as a recording MBID |
//! | [`provider`] | an untyped "external id" string of unknown origin |
//! | [`credit`] | a stored display string drifting from the credited artists; two primary aliases |
//! | [`name`], [`path`] | a FAT-unsafe filename, or a path escaping the library root |
//! | [`naming`] | a name pattern that climbs out with `..`, makes an empty folder, or names two songs alike |
//! | [`library_file`] | the scanner, the watcher and the playlist import disagreeing on which files count |
//! | [`cue`] | an album in one file divided by half a sheet, or by the sheet of another file |
//! | [`audio`] | re-encoding a lossy file (Opus is only ever made from a [`audio::LosslessFile`]) |
//! | [`asset`] | a copy's origin left behind by a move; an owner's provenance overwritten by a guess |
//! | [`pipeline`] | placing a track that was never reviewed |
//! | [`why`] | a recommendation or match without an explanation |
//! | [`time`], [`listen`] | counting seeked-over time as heard; mixing raw events with counted listens; a listen without its origin |
//! | [`lyrics`] | synced lyrics out of order or empty; an LRC header (`[length: 03:21]`) shown as a lyric line; a stored row whose timing disagrees with its text |
//! | [`like`] | a third, stored "no feeling" state; a Subsonic unstar erasing a hate |
//! | [`playlist`] | a viewer editing a shared playlist; a playlist entry dropped because it didn't match; a reorder rewriting every row |
//! | [`rating`] | a zero-star rating stored as a rating; a rating aimed at an edition instead of its album |
//! | [`matching`] | a fuzzy match accepted without a reason, or on names alone when the lengths say "another version" |
//! | [`link`] | a scrobble linked to a recording without a reason, or a person's link overwritten by a guess |
//! | [`outbox`] | resending an acknowledged listen; giving up on a listen because of a temporary outage; asking Last.fm to delete |
//! | [`review`] | an interview taken for the review of an album; an album credited to a magazine's headline |
//! | [`retry`] | an outside-service error that was never classified (tuna cached transient errors) |
//! | [`secret`] | a token printed in a log |
//! | [`scope`] | an API route without an authorisation requirement |
//! | [`change`] | an entity whose changes never reach the clients' sync |
//! | [`queue`] | a queue edit hitting the wrong entry, a dangling "now playing", two devices overwriting each other |
//! | [`stream`] | a stream id of the wrong shape (a URL where a video id belongs); a provider spelled differently in SQL and JSON; extractor warnings reported as healthy |
//! | [`title`] | a remaster counted as another recording; a real title suffix ("Part One") cut away as decoration |
//! | [`identity`] | a merge without typed evidence; two MusicBrainz-split recordings merged on their names |
//! | [`catalog`] | a default edition shown without the reason the rule picked it; a read that forgets hidden rows exist |
//! | [`tags`] | a tag field written where no player reads it; two fields in one place |
//! | [`source`] | a value whose source can't be named ("some provider"); a narrow source list drifting from the one vocabulary |
//! | [`wire`] | an enum spelled one way in SQL and another in JSON |
//! | `openapi` (feature) | a generated client whose ids are interchangeable integers |

pub mod asset;
pub mod audio;
pub mod catalog;
pub mod change;
pub mod concert;
pub mod copy_rule;
pub mod credit;
pub mod cue;
pub mod curation;
pub mod device;
pub mod download;
pub mod entity;
pub mod genre;
pub mod guests;
pub mod id;
pub mod identity;
pub mod joint;
pub mod key;
pub mod library_file;
pub mod library_op;
pub mod like;
pub mod link;
pub mod listen;
pub mod login;
pub mod loudness;
pub mod lyrics;
pub mod lyrics_file;
pub mod matching;
pub mod name;
pub mod naming;
pub mod num;
#[cfg(feature = "openapi")]
pub mod openapi;
pub mod other_script;
pub mod outbox;
pub mod path;
pub mod path_rules;
pub mod picture;
pub mod pipeline;
pub mod play_origin;
pub mod playlist;
pub mod provider;
pub mod quality;
pub mod queue;
pub mod radio;
pub mod rating;
pub mod recommend;
pub mod release;
pub mod retry;
pub mod review;
pub mod same_artist;
pub mod scope;
pub mod secret;
pub mod settings;
pub mod shuffle;
pub mod skip;
pub mod smart;
pub mod songs_near;
pub mod source;
pub mod split;
pub mod stream;
pub mod stream_evidence;
pub mod stream_match;
pub mod tags;
pub mod taste_map;
pub mod time;
pub mod title;
pub mod upload;
pub mod user;
pub mod waveform;
pub mod why;
pub mod wire;
mod words;
