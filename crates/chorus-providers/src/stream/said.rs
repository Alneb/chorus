//! Why a streaming service gave nothing, in words for whoever pressed play: the service limits this server, it can't
//! be reached from here, it keeps this song from us, or chorus can't read it any more. The errors' own texts are for
//! the log; every app shows these ([`StreamError::said`]).

use chorus_domain::stream::ProviderId;
use chorus_domain::time::UnixMs;

use super::{StreamError, budget};

/// What kind of trouble it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// The service refuses this server: a bot check, a 429.
    Limited,
    /// The same, and no Invidious site ([`super::invidious`]) helps either.
    NoSiteEither,
    /// chorus itself waits, so that the service doesn't refuse it.
    HoldsBack,
    Country,
    /// An age check, members only, paid.
    Account,
    /// Only the service's own apps can decode it.
    OwnApps,
    /// A premiere, a live event to come.
    NotYet,
    /// Its page is there, without a way to hear it.
    NotPlayed,
    /// No answer from it, or not in time.
    NoAnswer,
    /// It failed itself (HTTP 5xx).
    Down,
    /// It gave an address, and then not the audio.
    Refused,
    /// chorus can't read its answers any more.
    Changed,
    Unknown,
}

/// In the message of every error of [`Cause::NoSiteEither`].
pub(super) const NO_SITE: &str = "no Invidious site gave the song";

impl Cause {
    /// Of an error's text: yt-dlp's (`handlers.py` sorts by the same words), a client's, or our own.
    pub fn of(message: &str) -> Self {
        const WORDS: [(Cause, &[&str]); 8] = [
            (Cause::Country, &["in your country", "geo restrict", "geo-restrict", "in your location"]),
            (
                Cause::Account,
                &[
                    "confirm your age",
                    "age-restricted",
                    "age restricted",
                    "inappropriate for some users",
                    "members-only",
                    "join this channel",
                    "requires payment",
                ],
            ),
            (Cause::OwnApps, &["drm protected"]),
            (Cause::NotYet, &["live event will begin", "premieres in"]),
            (Cause::Down, &["http error 5", "http 5", "refused the stream (5"]),
            (Cause::Refused, &["refused the stream"]),
            (Cause::Changed, &["extractor is failing"]),
            (
                Cause::NoAnswer,
                &[
                    "took too long",
                    "timed out",
                    "timeout",
                    "connect",
                    "name resolution",
                    "dns",
                    "unreachable",
                    "no answer",
                ],
            ),
        ];
        if message.contains(NO_SITE) {
            return Self::NoSiteEither;
        }
        if budget::refuses(message) {
            return Self::Limited;
        }
        let m = message.to_lowercase();
        WORDS.iter().find(|(_, words)| words.iter().any(|w| m.contains(w))).map_or(Self::Unknown, |(cause, _)| *cause)
    }

    /// Whether it is about this one song: asking again won't help.
    pub(super) const fn is_the_songs(self) -> bool {
        matches!(self, Self::Country | Self::Account | Self::OwnApps | Self::NotYet | Self::NotPlayed)
    }

    /// The sentence, without its end.
    pub fn says(self, provider: ProviderId) -> String {
        let service = provider.display_name();
        match self {
            Self::Limited => format!("{service} refuses this server, which asked it too often"),
            Self::NoSiteEither => format!("{service} refuses this server, which asked it too often, and {NO_SITE}"),
            Self::HoldsBack => format!("chorus is holding back so that {service} doesn't block this server"),
            Self::Country => format!("{service} doesn't offer this song in the server's country"),
            Self::Account => format!("{service} only plays this song to people who are signed in there"),
            Self::OwnApps => format!("{service} lets only its own apps play this song"),
            Self::NotYet => format!("this song isn't out yet on {service}"),
            Self::NotPlayed => format!("{service} doesn't let this song be played, only bought if at all"),
            Self::NoAnswer => format!("the server gets no answer from {service}"),
            Self::Down => format!("{service} has a problem of its own"),
            Self::Refused => format!("{service} refused to send this song"),
            Self::Changed => format!("{service} changed something that chorus can't read yet"),
            Self::Unknown => format!("{service} gives this server nothing right now"),
        }
    }
}

impl StreamError {
    /// What an app shows: who is in trouble, and until when chorus waits if that is known.
    pub fn said(&self) -> String {
        match self {
            Self::NotFound => "this song is no longer on its streaming service".to_owned(),
            Self::Unavailable(p, m) => match Cause::of(m) {
                Cause::Unknown => format!("{}: {m}", Cause::Unknown.says(*p)),
                Cause::Limited => refused(*p),
                cause => cause.says(*p),
            },
            Self::Timeout(p) => Cause::NoAnswer.says(*p),
            Self::CircuitOpen(p, until, cause) => {
                format!("{}; {}", cause.says(*p), waits(*cause, *until))
            }
            Self::Broken(p, m) if budget::refuses(m) => refused(*p),
            Self::Broken(p, _) => Cause::Changed.says(*p),
            Self::Busy(..) => {
                "chorus is restarting the part that reads the streaming services; try again in a moment".to_owned()
            }
            Self::Withheld(p, cause) => cause.says(*p),
            Self::Unsupported(..) | Self::BadRequest(_) => self.to_string(),
        }
    }
}

/// What happens until `until`: chorus asks nothing of a service that refuses it, so another try sooner is no use.
fn waits(cause: Cause, until: UnixMs) -> String {
    let left = u64::try_from(until.0.saturating_sub(crate::http::now().0)).unwrap_or(0);
    let min = left.div_ceil(60_000).max(1);
    match cause {
        Cause::Limited => format!("chorus asks it again in {min} min"),
        _ => format!("try again in {min} min"),
    }
}

/// The refusal itself: the pause it began is the budget's to tell.
fn refused(provider: ProviderId) -> String {
    let said = Cause::Limited.says(provider);
    let youtube = matches!(provider, ProviderId::YouTube | ProviderId::YtMusic);
    match budget::shared().filter(|_| youtube).and_then(|b| b.refused_until()) {
        Some(until) => format!("{said}; {}", waits(Cause::Limited, until)),
        None => said,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::ExtractError;

    const P: ProviderId = ProviderId::YouTube;

    #[test]
    fn each_trouble_has_its_own_words() {
        for (message, cause) in [
            ("ERROR: [youtube] x: Sign in to confirm you're not a bot", Cause::Limited),
            ("HTTP Error 429: Too Many Requests", Cause::Limited),
            ("it refused the stream (429 Too Many Requests)", Cause::Limited),
            ("it refused the stream (403 Forbidden)", Cause::Refused),
            ("Unable to download API page: HTTP Error 503: Service Unavailable", Cause::Down),
            ("[Errno -3] Temporary failure in name resolution", Cause::NoAnswer),
            ("YouTube took too long", Cause::NoAnswer),
            ("YouTube's extractor is failing: KeyError", Cause::Changed),
            ("down", Cause::Unknown),
        ] {
            assert_eq!(Cause::of(message), cause, "{message}");
        }
        assert_eq!(StreamError::Unavailable(P, "HTTP 429".into()).said(), Cause::Limited.says(P));
        assert_eq!(
            StreamError::Unavailable(P, "down".into()).said(),
            "YouTube gives this server nothing right now: down"
        );
    }

    #[test]
    fn when_no_site_helps_both_refusals_are_told() {
        let until = UnixMs(crate::http::now().0 + 90_000);
        let both = "YouTube refuses this server, which asked it too often, and no Invidious site gave the song";
        let e = StreamError::CircuitOpen(P, until, Cause::NoSiteEither);
        assert_eq!(e.said(), format!("{both}; try again in 2 min"));
        assert!(budget::keeps_out(&e));
        let e = StreamError::Unavailable(P, format!("YouTube refuses this server, and {NO_SITE}: HTTP 429"));
        assert_eq!(e.said(), both);
        assert!(budget::keeps_out(&e));
    }

    /// yt-dlp says these as "not found"; the song is there, only not for us.
    #[test]
    fn a_song_kept_from_us_is_not_a_missing_one() {
        let e = |m: &str| StreamError::from_extract(P, ExtractError::NotFound(m.into()));
        let country = e("ERROR: [youtube] x: The uploader has not made this video available in your country");
        assert_eq!(country, StreamError::Withheld(P, Cause::Country));
        assert!(!country.trips_breaker());
        assert_eq!(e("ERROR: [youtube] x: Sign in to confirm your age"), StreamError::Withheld(P, Cause::Account));
        assert_eq!(e("ERROR: [youtube] x: Video unavailable"), StreamError::NotFound);
    }

    #[test]
    fn a_pause_says_why_and_for_how_long() {
        let until = UnixMs(crate::http::now().0 + 90_000);
        assert_eq!(
            StreamError::CircuitOpen(P, until, Cause::Limited).said(),
            "YouTube refuses this server, which asked it too often; chorus asks it again in 2 min"
        );
        assert_eq!(
            StreamError::CircuitOpen(P, until, Cause::NoAnswer).said(),
            "the server gets no answer from YouTube; try again in 2 min"
        );
    }
}
