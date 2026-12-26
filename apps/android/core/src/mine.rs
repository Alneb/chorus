//! A person's own settings, the accounts their listens go to, and the journal of their marks. They are the
//! server's, the same on every device, except this phone's own stream quality.

use std::sync::Arc;

use chorus_client_core::account_settings::{self, Linked, account_detail, quality_label};
use chorus_client_core::format::{capital, plural};
use chorus_client_core::journal::{keys, mark_line, marks_joined, names_for, refusal_line};
use chorus_domain::copy_rule::Network;
use chorus_domain::id::EventUid;
use chorus_domain::outbox::Sink;
use chorus_domain::quality::{Quality, StreamQuality};
use chorus_domain::review::Reviewer;
use chorus_domain::settings::WhoseSongs;
use chorus_domain::shuffle::Algorithm;
use chorus_wire::settings::{UserSettingsDto, UserSettingsPatch};
use chorus_wire::sinks::{PastSent, PastWanted, SinkDto};

use crate::app::Chorus;
use crate::lists::Change;
use crate::live::Live;
use crate::views::Trouble;

/// Choices are places in their lists.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Settings {
    /// What music can be sent as, the best first.
    pub qualities: Vec<String>,
    pub wifi: u32,
    pub mobile: u32,
    /// This phone's own choice, whatever the network; `None`: it follows the two above.
    pub here: Option<u32>,
    pub shufflers: Vec<String>,
    pub shuffler: u32,
    pub whose_songs: Vec<String>,
    /// Whose come first among the songs to try.
    pub songs_to_try: u32,
    /// The magazines whose praised albums can be suggested.
    pub magazines: Vec<Magazine>,
    /// Hidden songs, albums and artists are shown all the same.
    pub show_hidden: bool,
    /// ListenBrainz's weekly playlists are brought here.
    pub weeklies: bool,
    /// Loving a streamed song has the server fetch its file.
    pub love_owns: bool,
    /// Similar songs follow the last one of the queue.
    pub go_on: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Setting {
    Wifi {
        quality: u32,
    },
    Mobile {
        quality: u32,
    },
    Here {
        quality: Option<u32>,
    },
    Shuffler {
        which: u32,
    },
    ShowHidden {
        on: bool,
    },
    Weeklies {
        on: bool,
    },
    LoveOwns {
        on: bool,
    },
    GoOn {
        on: bool,
    },
    SongsToTry {
        which: u32,
    },
    /// Trust a magazine (its place in [`Settings::magazines`]), or no longer.
    Magazine {
        which: u32,
        on: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Magazine {
    pub name: String,
    /// What it writes about.
    pub about: String,
    pub on: bool,
}

/// An account listens are sent to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Scrobbler {
    pub id: String,
    /// "ListenBrainz · alice".
    pub name: String,
    /// What waits, and what went wrong.
    pub note: String,
    pub on: bool,
    /// It takes past listens ([`Chorus::past_listens`]).
    pub takes_past: bool,
}

/// The past listens an account wasn't sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PastListens {
    pub others: u64,
    /// More, that came from its own service: only when the account is empty.
    pub from_there: u64,
}

/// Past listens, on their way to an account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PastOnItsWay {
    pub says: String,
    pub scrobblers: Scrobblers,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Scrobblers {
    pub accounts: Vec<Scrobbler>,
    /// This server can link Last.fm.
    pub lastfm: bool,
}

/// A Last.fm account being linked: approve it on the page, then finish.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Linking {
    pub url: String,
    pub token: String,
}

const WHOSE_SONGS: [(WhoseSongs, &str); 3] = [
    (WhoseSongs::Both, "As they come"),
    (WhoseSongs::Familiar, "Artists I play first"),
    (WhoseSongs::New, "New artists first"),
];

const SHUFFLERS: [(Algorithm, &str); 5] = [
    (Algorithm::Spread, "Balanced"),
    (Algorithm::Weighted, "Favourites"),
    (Algorithm::Forgotten, "Not heard in a long time"),
    (Algorithm::Unplayed, "Never played"),
    (Algorithm::Pure, "Fully random"),
];

#[uniffi::export]
impl Chorus {
    pub async fn settings(self: Arc<Self>) -> Result<Settings, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { settings(&live).await }).await
    }

    /// Change one of them; all of them as they are then.
    pub async fn change_setting(self: Arc<Self>, to: Setting) -> Result<Settings, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let client = &live.session.client;
            if let Setting::Here { quality } = to {
                let quality = quality.map(level).transpose()?;
                let quality = quality.map(|q| StreamQuality { wifi: q, mobile: q });
                let device = live.session.device_id;
                account_settings::set_device_quality(client, device, quality).await.map_err(Trouble::of)?;
            } else {
                let now = client.api().my_settings().await.map_err(Trouble::of)?;
                account_settings::change(client, &patch(now, to)?).await.map_err(Trouble::of)?;
                crate::playlists::pulled(&live).await;
                live.library_changed().await;
            }
            settings(&live).await
        })
        .await
    }

    pub async fn scrobblers(self: Arc<Self>) -> Result<Scrobblers, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { scrobblers(&live).await }).await
    }

    /// Send listens to an account, or hold them back.
    pub async fn switch_scrobbler(self: Arc<Self>, account: String, on: bool) -> Result<Scrobblers, Trouble> {
        let live = self.signed_in()?;
        let id = account.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().set_sink_enabled(id, on).await.map_err(Trouble::of)?;
            scrobblers(&live).await
        })
        .await
    }

    /// Send what waits now.
    pub async fn retry_scrobbler(self: Arc<Self>, account: String) -> Result<Scrobblers, Trouble> {
        let live = self.signed_in()?;
        let id = account.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().retry_sink(id).await.map_err(Trouble::of)?;
            scrobblers(&live).await
        })
        .await
    }

    /// How many past listens an account wasn't sent, to say before they are.
    pub async fn past_listens(self: Arc<Self>, account: String) -> Result<PastListens, Trouble> {
        let live = self.signed_in()?;
        let id = account.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let left = live.session.client.api().past(id).await.map_err(Trouble::of)?;
            Ok(PastListens { others: left.listens, from_there: left.from_there })
        })
        .await
    }

    /// Send them, the newest first. `from_there`: also those that came from its own service.
    pub async fn send_past_listens(
        self: Arc<Self>,
        account: String,
        from_there: bool,
    ) -> Result<PastOnItsWay, Trouble> {
        let live = self.signed_in()?;
        let id = account.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let sent = live.session.client.api().send_past(id, PastWanted { from_there }).await.map_err(Trouble::of)?;
            Ok(PastOnItsWay { says: on_its_way(sent), scrobblers: scrobblers(&live).await? })
        })
        .await
    }

    /// Forget an account, and what waits for it.
    pub async fn remove_scrobbler(self: Arc<Self>, account: String) -> Result<Scrobblers, Trouble> {
        let live = self.signed_in()?;
        let id = account.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().remove_sink(id).await.map_err(Trouble::of)?;
            scrobblers(&live).await
        })
        .await
    }

    /// Link ListenBrainz with the token of its settings page.
    pub async fn link_listenbrainz(self: Arc<Self>, token: String) -> Result<Scrobblers, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            account_settings::connect_listenbrainz(&live.session.client, &token).await.map_err(Trouble::of)?;
            scrobblers(&live).await
        })
        .await
    }

    pub async fn link_lastfm(self: Arc<Self>) -> Result<Linking, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let started = account_settings::start_lastfm(&live.session.client).await.map_err(Trouble::of)?;
            Ok(Linking { url: started.url, token: started.token })
        })
        .await
    }

    /// `None`: it wasn't approved yet.
    pub async fn finish_lastfm(self: Arc<Self>, token: String) -> Result<Option<Scrobblers>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            match account_settings::finish_lastfm(&live.session.client, &token).await.map_err(Trouble::of)? {
                Linked::Done(_) => scrobblers(&live).await.map(Some),
                Linked::NotApproved => Ok(None),
            }
        })
        .await
    }

    /// A person's own marks, the newest first; `before`: the last one read.
    pub async fn my_changes(self: Arc<Self>, before: Option<String>) -> Result<Vec<Change>, Trouble> {
        let live = self.signed_in()?;
        let before = before.map(|b| b.parse()).transpose().map_err(Trouble::of)?;
        self.on_core(async move {
            let client = &live.session.client;
            let page = client.api().my_journal(before, Some(100)).await.map_err(Trouble::of)?;
            let names = names_for(client.reads(), keys(&page.items, &[])).await.map_err(Trouble::of)?;
            let line = |m, twin: bool| if twin { refusal_line(m, &names) } else { mark_line(m, &names) };
            let rows = marks_joined(&page.items).into_iter().map(|(m, twin)| Change {
                // The older half: the next page is read from the last id here.
                id: twin.unwrap_or(m).id.to_string(),
                twin: twin.map(|_| m.id.to_string()),
                text: capital(&line(m, twin.is_some())),
                at_ms: m.at.0,
                stands: m.undone_by.is_none() && m.mark.is_some(),
            });
            Ok(rows.collect())
        })
        .await
    }

    pub async fn undo_my_change(self: Arc<Self>, change: String, twin: Option<String>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let halves = twin.into_iter().chain([change]).map(|id| id.parse::<EventUid>().map_err(Trouble::of));
        let halves = halves.collect::<Result<Vec<_>, _>>()?;
        self.on_core(async move {
            for half in halves {
                live.session.client.api().undo_my_change(half).await.map_err(Trouble::of)?;
            }
            crate::playlists::pulled(&live).await;
            live.read_marks().await;
            Ok(())
        })
        .await
    }

    /// The phone has a network, or none at all: then nothing waits for the server.
    pub fn online(&self, on: bool) {
        if let Ok(live) = self.signed_in() {
            live.session.network(on);
        }
    }

    /// Offline mode: only what is on this phone, and no network used, until it is turned off.
    pub fn offline_mode(&self, on: bool) -> Result<(), Trouble> {
        self.signed_in()?.session.rest(on).map_err(Trouble::of)
    }

    /// The network counts what is loaded: the server sends music as set for mobile data.
    pub fn metered(&self, on: bool) {
        if let Ok(live) = self.signed_in() {
            let network = if on { Network::Mobile } else { Network::Wifi };
            live.session.client.api().line().on_network(network);
        }
    }
}

async fn settings(live: &Live) -> Result<Settings, Trouble> {
    let client = &live.session.client;
    let device = account_settings::device_quality(client, live.session.device_id);
    let (mine, here) = tokio::try_join!(client.api().my_settings(), device).map_err(Trouble::of)?;
    let shuffler = SHUFFLERS.iter().position(|(a, _)| *a == mine.shuffle_algorithm);
    let whose = WHOSE_SONGS.iter().position(|(w, _)| *w == mine.songs_to_try);
    Ok(Settings {
        qualities: Quality::ALL.iter().map(|q| quality_label(*q)).collect(),
        wifi: place(mine.stream_quality.wifi),
        mobile: place(mine.stream_quality.mobile),
        here: here.map(|q| place(q.wifi)),
        shufflers: SHUFFLERS.iter().map(|(_, says)| (*says).to_owned()).collect(),
        shuffler: number(shuffler.unwrap_or(0)),
        whose_songs: WHOSE_SONGS.iter().map(|(_, says)| (*says).to_owned()).collect(),
        songs_to_try: number(whose.unwrap_or(0)),
        magazines: Reviewer::ALL.iter().map(|r| magazine(*r, mine.reviewers.has(*r))).collect(),
        show_hidden: mine.show_hidden,
        weeklies: mine.lb_weeklies,
        love_owns: mine.like_owns,
        go_on: mine.keep_playing,
    })
}

fn magazine(r: Reviewer, on: bool) -> Magazine {
    Magazine { name: r.name().to_owned(), about: capital(r.about()), on }
}

fn patch(mine: UserSettingsDto, to: Setting) -> Result<UserSettingsPatch, Trouble> {
    let now = mine.stream_quality;
    let none = UserSettingsPatch::default();
    Ok(match to {
        Setting::Wifi { quality } => {
            UserSettingsPatch { stream_quality: Some(StreamQuality { wifi: level(quality)?, ..now }), ..none }
        }
        Setting::Mobile { quality } => {
            UserSettingsPatch { stream_quality: Some(StreamQuality { mobile: level(quality)?, ..now }), ..none }
        }
        Setting::Shuffler { which } => {
            let one = usize::try_from(which).ok().and_then(|w| SHUFFLERS.get(w));
            let one = one.ok_or_else(|| Trouble::of("There is no such shuffler."))?;
            UserSettingsPatch { shuffle_algorithm: Some(one.0), ..none }
        }
        Setting::ShowHidden { on } => UserSettingsPatch { show_hidden: Some(on), ..none },
        Setting::Weeklies { on } => UserSettingsPatch { lb_weeklies: Some(on), ..none },
        Setting::LoveOwns { on } => UserSettingsPatch { like_owns: Some(on), ..none },
        Setting::SongsToTry { which } => {
            let one = usize::try_from(which).ok().and_then(|w| WHOSE_SONGS.get(w));
            let one = one.ok_or_else(|| Trouble::of("There is no such choice."))?;
            UserSettingsPatch { songs_to_try: Some(one.0), ..none }
        }
        Setting::Magazine { which, on } => {
            let one = usize::try_from(which).ok().and_then(|w| Reviewer::ALL.get(w));
            let one = one.ok_or_else(|| Trouble::of("There is no such magazine."))?;
            UserSettingsPatch { reviewers: Some(mine.reviewers.with(*one, on)), ..none }
        }
        Setting::GoOn { on } => UserSettingsPatch { keep_playing: Some(on), ..none },
        Setting::Here { .. } => none,
    })
}

fn level(place: u32) -> Result<Quality, Trouble> {
    let q = usize::try_from(place).ok().and_then(|p| Quality::ALL.get(p));
    q.copied().ok_or_else(|| Trouble::of("There is no such quality."))
}

fn place(q: Quality) -> u32 {
    number(Quality::ALL.iter().position(|x| *x == q).unwrap_or(0))
}

fn number(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(0)
}

async fn scrobblers(live: &Live) -> Result<Scrobblers, Trouble> {
    let all = live.session.client.api().sinks().await.map_err(Trouble::of)?;
    Ok(Scrobblers { accounts: all.accounts.iter().map(scrobbler).collect(), lastfm: all.lastfm_available })
}

fn on_its_way(sent: PastSent) -> String {
    if sent.queued == 0 {
        return "All of them are there already, or on their way.".to_owned();
    }
    let many = |n: u64, word| plural(usize::try_from(n).unwrap_or(usize::MAX), word);
    format!("{} on the way. It takes about {}.", many(sent.queued, "listen"), many(sent.minutes, "minute"))
}

fn scrobbler(s: &SinkDto) -> Scrobbler {
    Scrobbler {
        id: s.id.to_string(),
        name: format!("{} · {}", crate::beyond::link_name(s.protocol.as_str()), s.account_name),
        note: account_detail(s),
        on: s.enabled,
        takes_past: s.protocol == Sink::ListenBrainz,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_setting_changes_and_the_other_network_stays() {
        let quality = StreamQuality { wifi: Quality::Original, mobile: Quality::Low };
        let now = UserSettingsDto {
            stream_quality: quality,
            reviewers: [Reviewer::Quietus].into_iter().collect(),
            ..UserSettingsDto::default()
        };
        let both = patch(now, Setting::Magazine { which: 0, on: true }).unwrap().reviewers.unwrap();
        assert_eq!(
            both.iter().collect::<Vec<_>>(),
            [Reviewer::BandcampDaily, Reviewer::Quietus],
            "one more, not one alone"
        );
        let to = Setting::Wifi { quality: place(Quality::High) };
        let changed = patch(now, to).unwrap();
        assert_eq!(changed.stream_quality, Some(StreamQuality { wifi: Quality::High, mobile: Quality::Low }));
        assert_eq!(changed.show_hidden, None);
        assert!(patch(now, Setting::Shuffler { which: 9 }).is_err());
    }

    #[test]
    fn the_past_on_its_way_is_counted() {
        assert_eq!(
            on_its_way(PastSent { queued: 106_361, minutes: 36 }),
            "106361 listens on the way. It takes about 36 minutes."
        );
        assert_eq!(on_its_way(PastSent { queued: 1, minutes: 1 }), "1 listen on the way. It takes about 1 minute.");
        assert!(on_its_way(PastSent { queued: 0, minutes: 0 }).starts_with("All of them"));
    }

    #[test]
    fn a_line_begins_with_a_capital() {
        assert_eq!(capital("loved “Archangel”"), "Loved “Archangel”");
        assert_eq!(capital(""), "");
    }
}
