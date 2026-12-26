//! The hub without sockets: who is told what, and what a lost phone, a late answer or two
//! handoffs at once do to the session (the state machine's own tests are in `session`).

use chorus_domain::id::Uid;
use chorus_domain::listen::LONGEST_SONG;

use super::session::ANSWER_WITHIN_MS;
use super::*;

const U: Id<User> = Id::from_raw(1);

/// One client: its connection, its device id, and what it was sent.
struct Client {
    conn: EndpointId,
    id: EndpointId,
    rx: mpsc::Receiver<ConnectOut>,
}

impl Client {
    /// Connected and announced; what it is sent for that is still unread, and its `id` not known.
    fn join_quietly(hub: &Hub, name: &str, at: i64) -> Self {
        let (conn, rx) = hub.join(U, Some(Uid::from_u128(10)), UnixMs(at));
        let c = Self { conn, id: conn, rx };
        let instance = Some(InstanceId(name.into()));
        c.say(hub, ClientMsg::Announce { name: name.into(), can_play: true, instance }, at);
        c
    }

    fn join(hub: &Hub, name: &str, at: i64) -> Self {
        let mut c = Self::join_quietly(hub, name, at);
        c.id = c
            .drain()
            .iter()
            .filter_map(|m| if let ConnectOut::Welcome { endpoint } = m { Some(*endpoint) } else { None })
            .next_back()
            .unwrap();
        c
    }

    fn say(&self, hub: &Hub, msg: ClientMsg, at: i64) -> Option<SavePosition> {
        hub.handle(U, self.conn, msg, UnixMs(at)).unwrap()
    }

    fn claim(&self, hub: &Hub, at: i64) {
        self.say(hub, ClientMsg::Claim { position_ms: 0, entry: None, speed: Speed::default() }, at);
    }

    fn report(&self, hub: &Hub, epoch: Epoch, playing: bool, position_ms: u64, at: i64) -> Option<SavePosition> {
        let msg = ClientMsg::State {
            epoch: Some(epoch),
            playing,
            position_ms,
            entry: None,
            volume: None,
            speed: Speed::default(),
        };
        self.say(hub, msg, at)
    }

    fn pick(&self, hub: &Hub, to: &Self, at: i64) -> Option<SavePosition> {
        self.say(hub, ClientMsg::Transfer { to: to.id, play: true, position_ms: None }, at)
    }

    fn drain(&mut self) -> Vec<ConnectOut> {
        std::iter::from_fn(|| self.rx.try_recv().ok()).collect()
    }

    fn commands(&mut self) -> Vec<Command> {
        let commands = |m| if let ConnectOut::Command { command, .. } = m { Some(command) } else { None };
        self.drain().into_iter().filter_map(commands).collect()
    }

    /// The turn the one `start` waiting for this client names.
    fn started(&mut self) -> Epoch {
        match self.commands().as_slice() {
            [Command::Handoff(Handoff::Start { epoch, .. })] => *epoch,
            other => panic!("not one start: {other:?}"),
        }
    }

    fn stopped(&mut self) -> bool {
        matches!(self.commands().as_slice(), [Command::Handoff(Handoff::Stop { .. })])
    }
}

/// What a client that joins now is shown.
fn view(hub: &Hub, at: i64) -> PlayerView {
    let (conn, mut rx) = hub.join(U, None, UnixMs(at));
    let mut seen = None;
    while let Ok(m) = rx.try_recv() {
        if let ConnectOut::Player(p) = m {
            seen = Some(p);
        }
    }
    hub.leave(U, conn, Departure::Closed, UnixMs(at));
    seen.unwrap()
}

/// A phone that plays, and a desk.
fn phone_plays(hub: &Hub) -> (Client, Client, Epoch) {
    let (mut phone, mut desk) = (Client::join(hub, "phone", 0), Client::join(hub, "desk", 0));
    phone.claim(hub, 1_000);
    let epoch = view(hub, 1_000).epoch;
    phone.drain();
    desk.drain();
    (phone, desk, epoch)
}

#[test]
fn a_new_connection_is_told_who_it_is_and_what_plays_now() {
    let hub = Hub::new();
    let (phone, ..) = phone_plays(&hub);
    let (web, mut rx) = hub.join(U, None, UnixMs(4_000));
    assert_eq!(rx.try_recv(), Ok(ConnectOut::Welcome { endpoint: web }));
    let Ok(ConnectOut::Devices { endpoints }) = rx.try_recv() else { panic!() };
    assert_eq!(endpoints.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["phone", "desk"]);
    let Ok(ConnectOut::Player(p)) = rx.try_recv() else { panic!() };
    // The position is true when it is sent, so a client needs no clock but its own.
    assert_eq!((p.active, p.position_ms, p.at), (Some(phone.id), 3_000, Some(UnixMs(4_000))));
    // Other users see none of it.
    let (_, mut other) = hub.join(Id::from_raw(2), None, UnixMs(4_000));
    other.try_recv().unwrap();
    assert_eq!(other.try_recv(), Ok(ConnectOut::Devices { endpoints: vec![] }));
}

#[test]
fn remote_control_reaches_the_player_only() {
    let hub = Hub::new();
    let (mut phone, mut desk) = (Client::join(&hub, "phone", 0), Client::join(&hub, "desk", 0));
    let pause = ClientMsg::Command { target: None, command: Remote::Pause };
    assert_eq!(hub.handle(U, desk.conn, pause.clone(), UnixMs(0)), Err(ConnectError::NoActivePlayer));
    phone.claim(&hub, 1);
    let epoch = view(&hub, 1).epoch;
    phone.drain();
    desk.say(&hub, pause, 2);
    assert_eq!(phone.commands(), [Command::Remote(Remote::Pause)]);
    assert_eq!(desk.commands(), []);
    assert_eq!(phone.report(&hub, epoch, false, 42, 9).map(|s| s.ms), Some(42), "a pause is worth saving");
}

#[test]
fn a_handoff_stops_the_old_player_once_the_new_one_sounds() {
    let hub = Hub::new();
    let (mut phone, mut desk, _) = phone_plays(&hub);
    assert_eq!(phone.pick(&hub, &desk, 4_000).map(|s| s.ms), Some(3_000));
    let start = desk.drain().into_iter().find_map(|m| match m {
        ConnectOut::Command { command: Command::Handoff(h @ Handoff::Start { .. }), .. } => Some(h),
        _ => None,
    });
    let Some(Handoff::Start { epoch, position_ms: 3_000, play: true }) = start else { panic!("{start:?}") };
    let p = view(&hub, 4_000);
    assert_eq!((p.active, p.moving_to, p.playing), (Some(phone.id), Some(desk.id), true));
    assert_eq!(phone.commands(), [], "the music goes on");
    desk.say(&hub, ClientMsg::Ack { epoch }, 4_100);
    desk.report(&hub, epoch, false, 0, 4_150);
    assert_eq!(phone.commands(), [], "also while it loads there");
    let p = view(&hub, 4_200);
    assert_eq!((p.active, p.moving_to, p.playing), (Some(phone.id), Some(desk.id), true));
    desk.report(&hub, epoch, true, 3_000, 5_000);
    assert!(phone.stopped());
    let p = view(&hub, 6_000);
    assert_eq!((p.active, p.moving_to, p.playing, p.position_ms), (Some(desk.id), None, true, 4_000));
}

/// "the phone said it was playing" (owner, 2026-12-22): the computer had answered, and made no sound.
#[test]
fn a_device_that_answers_and_stays_silent_is_never_said_to_play() {
    let hub = Hub::new();
    let (mut phone, mut desk, _) = phone_plays(&hub);
    phone.pick(&hub, &desk, 4_000);
    let epoch = desk.started();
    desk.say(&hub, ClientMsg::Ack { epoch }, 4_100);
    phone.drain();
    hub.tick(U, UnixMs(4_100 + SOUNDS_WITHIN_MS - 1));
    let p = view(&hub, 20_000);
    assert_eq!((p.active, p.playing), (Some(phone.id), true), "it plays on where it sounds");
    hub.tick(U, UnixMs(4_100 + SOUNDS_WITHIN_MS));
    let told = phone.drain();
    let failure = |m: &ConnectOut| matches!(m, ConnectOut::Failed { failure: ConnectFailure::CouldNotPlay { back: Some(b), .. } } if b == "phone");
    assert!(told.iter().any(failure), "{told:?}");
    assert!(!told.iter().any(|m| matches!(m, ConnectOut::Command { .. })), "it never stopped: {told:?}");
    assert!(desk.stopped());
    assert_eq!(view(&hub, 40_000).active, Some(phone.id));
}

#[test]
fn music_picked_on_while_it_loads_plays_where_it_arrives() {
    let hub = Hub::new();
    let (mut phone, mut desk, _) = phone_plays(&hub);
    phone.pick(&hub, &desk, 4_000);
    let epoch = desk.started();
    desk.say(&hub, ClientMsg::Ack { epoch }, 4_100);
    phone.drain();
    let mut web = Client::join(&hub, "web", 4_500);
    phone.pick(&hub, &web, 5_000);
    assert!(desk.stopped());
    let there = web.started();
    web.say(&hub, ClientMsg::Ack { epoch: there }, 5_001);
    web.report(&hub, there, true, 4_000, 6_000);
    assert!(phone.stopped());
    assert_eq!(view(&hub, 6_000).active, Some(web.id));
}

/// The buttons are for the music where it goes: it must not begin there after somebody paused it.
#[test]
fn music_paused_while_it_moves_stays_silent() {
    for at_the_phone in [true, false] {
        let hub = Hub::new();
        let (mut phone, mut desk, here) = phone_plays(&hub);
        phone.pick(&hub, &desk, 4_000);
        let epoch = desk.started();
        desk.say(&hub, ClientMsg::Ack { epoch }, 4_100);
        phone.drain();
        if at_the_phone {
            phone.report(&hub, here, false, 3_500, 5_000);
        } else {
            desk.say(&hub, ClientMsg::Command { target: None, command: Remote::Pause }, 5_000);
        }
        assert_eq!(desk.commands(), [Command::Remote(Remote::Pause)]);
        assert!(phone.stopped());
        let p = view(&hub, 5_000);
        assert_eq!((p.active, p.playing), (Some(desk.id), false));
    }
}

/// The owner's report (2026-12-14, item 11): handed to the browser and at once back, the browser
/// still loading, its late "playing" took the music away from the phone again.
#[test]
fn a_late_report_never_takes_playback_back() {
    let hub = Hub::new();
    let (mut phone, mut web, _) = phone_plays(&hub);
    phone.pick(&hub, &web, 2_000);
    let first = web.started();
    web.say(&hub, ClientMsg::Ack { epoch: first }, 2_001);
    phone.drain();
    phone.pick(&hub, &phone, 2_100);
    assert_eq!(phone.commands(), [], "it never stopped");
    assert!(web.stopped());
    web.report(&hub, first, true, 0, 2_200);
    assert_eq!(view(&hub, 2_200).active, Some(phone.id));
    assert_eq!(phone.commands(), [], "the phone plays on");
    assert!(web.stopped(), "and the browser is told again");
}

#[test]
fn two_handoffs_at_once_leave_one_player() {
    let hub = Hub::new();
    let (mut phone, mut desk, _) = phone_plays(&hub);
    let mut web = Client::join(&hub, "web", 1_500);
    phone.pick(&hub, &desk, 2_000);
    web.pick(&hub, &web, 2_001);
    let (to_desk, to_web) = (desk.drain(), web.started());
    let mut orders = to_desk.iter().filter_map(|m| match m {
        ConnectOut::Command { command: Command::Handoff(h), .. } => Some(h),
        _ => None,
    });
    let Some(Handoff::Start { epoch: stale, .. }) = orders.next() else { panic!("{to_desk:?}") };
    assert!(matches!(orders.next(), Some(Handoff::Stop { epoch }) if epoch >= stale), "{to_desk:?}");
    // The answers arrive in the wrong order.
    desk.say(&hub, ClientMsg::Ack { epoch: *stale }, 2_010);
    assert_eq!(view(&hub, 2_010).active, Some(phone.id));
    web.say(&hub, ClientMsg::Ack { epoch: to_web }, 2_020);
    web.report(&hub, to_web, true, 0, 2_020);
    assert!(phone.stopped());
    assert_eq!(view(&hub, 2_020).active, Some(web.id));
}

#[test]
fn a_device_that_does_not_answer_leaves_playback_where_it_was() {
    let hub = Hub::new();
    let (mut phone, desk, _) = phone_plays(&hub);
    phone.pick(&hub, &desk, 2_000);
    hub.tick(U, UnixMs(2_000 + ANSWER_WITHIN_MS - 1));
    assert_eq!(view(&hub, 2_500).moving_to, Some(desk.id));
    hub.tick(U, UnixMs(2_000 + ANSWER_WITHIN_MS));
    let told = phone.drain();
    let failure = ConnectFailure::NoAnswer { device: "desk".into() };
    assert!(told.contains(&ConnectOut::Failed { failure }), "{told:?}");
    let p = view(&hub, 8_000);
    assert_eq!((p.active, p.moving_to, p.playing), (Some(phone.id), None, true));
}

#[test]
fn a_player_that_leaves_during_a_handoff_leaves_its_position() {
    let hub = Hub::new();
    let (phone, desk, _) = phone_plays(&hub);
    phone.pick(&hub, &desk, 2_000);
    hub.leave(U, phone.conn, Departure::Closed, UnixMs(3_000));
    hub.tick(U, UnixMs(2_000 + ANSWER_WITHIN_MS));
    let after = view(&hub, 60_000);
    assert_eq!((after.active, after.moving_to), (None, None));
    assert_eq!((after.playing, after.position_ms), (false, 2_000), "nobody plays, so it stays where it was left");
}

#[test]
fn music_goes_back_when_the_new_device_can_not_play_it() {
    let hub = Hub::new();
    let (mut phone, mut desk, _) = phone_plays(&hub);
    phone.pick(&hub, &desk, 4_000);
    let there = desk.started();
    desk.say(&hub, ClientMsg::Ack { epoch: there }, 4_001);
    phone.drain();
    let why = || "no such file".to_owned();
    desk.report(&hub, there, false, 0, 5_000);
    desk.say(&hub, ClientMsg::CouldNotPlay { epoch: there, why: why() }, 5_000);
    let told = phone.drain();
    let failure = ConnectFailure::CouldNotPlay { device: "desk".into(), why: why(), back: Some("phone".into()) };
    assert!(told.contains(&ConnectOut::Failed { failure }), "{told:?}");
    assert!(!told.iter().any(|m| matches!(m, ConnectOut::Command { .. })), "it never stopped: {told:?}");
    let p = view(&hub, 5_001);
    assert_eq!((p.active, p.moving_to, p.playing), (Some(phone.id), None, true));
    let here = p.epoch;
    // The phone can't either: it stays there, silent, and is not passed to and fro.
    phone.say(&hub, ClientMsg::CouldNotPlay { epoch: here, why: why() }, 5_002);
    let p = view(&hub, 5_003);
    assert_eq!((p.active, p.moving_to, p.playing), (Some(phone.id), None, false));
}

#[test]
fn a_song_that_fails_later_stays_where_it_is() {
    let hub = Hub::new();
    let (mut phone, mut desk, stale) = phone_plays(&hub);
    phone.pick(&hub, &desk, 2_000);
    let epoch = desk.started();
    desk.say(&hub, ClientMsg::Ack { epoch }, 2_001);
    desk.report(&hub, epoch, true, 1_000, 2_500);
    phone.drain();
    let failed = |epoch| ClientMsg::CouldNotPlay { epoch, why: "decoder error".into() };
    phone.say(&hub, failed(stale), 2_600);
    assert!(view(&hub, 2_600).playing, "not the phone's turn");
    desk.say(&hub, failed(epoch), 9_000);
    let p = view(&hub, 9_000);
    assert_eq!((p.active, p.moving_to, p.playing), (Some(desk.id), None, false));
    let failure = ConnectFailure::CouldNotPlay { device: "desk".into(), why: "decoder error".into(), back: None };
    assert!(phone.drain().contains(&ConnectOut::Failed { failure }));
}

#[test]
fn picking_the_player_again_calls_a_handoff_off_without_a_gap() {
    let hub = Hub::new();
    let (mut phone, mut desk, _) = phone_plays(&hub);
    phone.pick(&hub, &desk, 2_000);
    let epoch = desk.started();
    phone.pick(&hub, &phone, 2_100);
    assert!(desk.stopped());
    assert_eq!(phone.commands(), [], "it never stopped");
    desk.say(&hub, ClientMsg::Ack { epoch }, 2_200);
    assert_eq!(view(&hub, 2_200).active, Some(phone.id));
}

#[test]
fn pressing_play_takes_over_and_an_idle_device_does_not() {
    let hub = Hub::new();
    let (mut phone, mut desk, epoch) = phone_plays(&hub);
    assert_eq!(desk.report(&hub, Epoch(7), false, 0, 1_100), None);
    assert_eq!(view(&hub, 1_100).active, Some(phone.id));
    desk.claim(&hub, 1_200);
    assert!(phone.stopped());
    assert_eq!(view(&hub, 1_200).active, Some(desk.id));
    desk.drain();
    phone.report(&hub, epoch, false, 5, 1_300);
    assert_eq!(view(&hub, 1_300).active, Some(desk.id));
    // A browser that never announced can't play, so it can't be picked.
    let (web, _rx) = hub.join(U, None, UnixMs(1_400));
    let to_web = ClientMsg::Transfer { to: web, play: true, position_ms: None };
    assert_eq!(hub.handle(U, desk.conn, to_web, UnixMs(1_400)), Err(ConnectError::UnknownEndpoint(web)));
}

#[test]
fn a_phone_changing_networks_stays_the_player() {
    let hub = Hub::new();
    let (phone, mut desk, epoch) = phone_plays(&hub);
    assert_eq!(hub.leave(U, phone.conn, Departure::Lost, UnixMs(5_000)).map(|s| s.ms), Some(4_000));
    let told = desk.drain();
    let Some(ConnectOut::Devices { endpoints }) = told.last() else { panic!("{told:?}") };
    assert_eq!(endpoints[0].presence, Presence::Reconnecting);
    let pause = ClientMsg::Command { target: None, command: Remote::Pause };
    assert_eq!(
        hub.handle(U, desk.conn, pause, UnixMs(5_001)),
        Err(ConnectError::Unreachable("phone".into())),
        "a command isn't lost in silence"
    );
    hub.tick(U, UnixMs(5_000 + GRACE_MS - 1));
    let again = Client::join(&hub, "phone", 19_000);
    assert_ne!(again.conn, phone.conn);
    assert_eq!(again.id, phone.id, "the same device");
    again.report(&hub, epoch, true, 18_500, 19_001);
    let p = view(&hub, 19_001);
    assert_eq!((p.active, p.epoch, p.position_ms), (Some(phone.id), epoch, 18_500));
}

#[test]
fn a_phone_that_does_not_come_back_is_dropped() {
    let hub = Hub::new();
    let (phone, mut desk, _) = phone_plays(&hub);
    hub.leave(U, phone.conn, Departure::Lost, UnixMs(5_000));
    desk.drain();
    assert_eq!(hub.tick(U, UnixMs(5_000 + GRACE_MS)).map(|s| s.ms), Some(4_000), "where it was when it went");
    let told = desk.drain();
    let failure = ConnectFailure::PlayerLost { device: "phone".into() };
    assert!(told.contains(&ConnectOut::Failed { failure }), "{told:?}");
    let p = view(&hub, 21_000);
    assert_eq!((p.active, p.playing, p.position_ms), (None, false, 4_000));
}

/// Android took the app's memory back, and it is opened again: it is a new one of the same sign-in and name.
#[test]
fn an_app_that_died_and_is_opened_again_does_not_see_itself_play() {
    let hub = Hub::new();
    let (phone, mut desk, epoch) = phone_plays(&hub);
    phone.report(&hub, epoch, true, 20_000, 2_000);
    hub.leave(U, phone.conn, Departure::Lost, UnixMs(5_000));
    let again = |name: &str| ClientMsg::Announce {
        name: name.into(),
        can_play: true,
        instance: Some(InstanceId("a new one".into())),
    };

    // Another device's coming changes nothing: the phone may only be between two networks.
    let (other, _rx) = hub.join(U, Some(Uid::from_u128(10)), UnixMs(6_000));
    hub.handle(U, other, again("kitchen"), UnixMs(6_000)).unwrap();
    assert!(view(&hub, 6_000).active.is_some());
    hub.leave(U, other, Departure::Closed, UnixMs(6_500));

    desk.drain();
    let (conn, _rx) = hub.join(U, Some(Uid::from_u128(10)), UnixMs(7_000));
    hub.handle(U, conn, again("phone"), UnixMs(7_000)).unwrap();
    let now = view(&hub, 7_000);
    assert_eq!((now.active, now.playing), (None, false));
    assert!(desk.drain().iter().any(|m| matches!(m, ConnectOut::Player(p) if p.active.is_none())), "the desk is told");
}

#[test]
fn a_phone_back_after_playback_moved_on_is_stopped() {
    let hub = Hub::new();
    let (phone, mut desk, epoch) = phone_plays(&hub);
    hub.leave(U, phone.conn, Departure::Lost, UnixMs(5_000));
    desk.claim(&hub, 6_000);
    desk.drain();
    let mut again = Client::join(&hub, "phone", 7_000);
    again.report(&hub, epoch, true, 6_000, 7_001);
    assert!(again.stopped());
    assert_eq!(view(&hub, 7_001).active, Some(desk.id));
}

/// After a restart the server knows of no player; one that still plays is it.
#[test]
fn a_device_that_kept_playing_over_a_restart_is_the_player_again() {
    let hub = Hub::new();
    let phone = Client::join(&hub, "phone", 1_000);
    phone.report(&hub, Epoch(77), false, 5, 1_001);
    assert_eq!(view(&hub, 1_001).active, None, "a paused one isn't: that is yesterday's song");
    phone.report(&hub, Epoch(77), true, 5, 1_002);
    let p = view(&hub, 1_002);
    assert_eq!((p.active, p.playing), (Some(phone.id), true));
    assert!(p.epoch > Epoch(77));
}

/// The owner's report (2026-12-15): the app showed yesterday's song.
#[test]
fn a_player_paused_long_ago_is_no_longer_the_player() {
    let hub = Hub::new();
    let (phone, _desk, epoch) = phone_plays(&hub);
    phone.report(&hub, epoch, false, 900, 2_000);
    // Saying so again and again doesn't make the pause younger.
    phone.report(&hub, epoch, false, 900, 2_000 + PAUSED_FOR_MS / 2);
    assert_eq!(hub.tick(U, UnixMs(2_000 + PAUSED_FOR_MS - 1)), None);
    assert_eq!(hub.tick(U, UnixMs(2_000 + PAUSED_FOR_MS)).map(|s| s.ms), Some(900));
    assert_eq!(view(&hub, 2_000 + PAUSED_FOR_MS).active, None);
}

#[test]
fn a_closed_tab_is_not_waited_for() {
    let hub = Hub::new();
    let (phone, mut desk, _) = phone_plays(&hub);
    assert_eq!(hub.leave(U, phone.conn, Departure::Closed, UnixMs(2_500)).map(|s| s.ms), Some(1_500));
    let told = desk.drain();
    assert!(matches!(told.last(), Some(ConnectOut::Devices { endpoints }) if endpoints.len() == 1), "{told:?}");
    assert_eq!(view(&hub, 2_500).active, None);
    assert_eq!(hub.connections(U), 1);
}

#[test]
fn a_connection_that_cannot_keep_up_is_closed_not_thinned_out() {
    let hub = Hub::new();
    let (phone, mut desk, _) = phone_plays(&hub);
    for i in 0..OUTBOX + 10 {
        phone.say(
            &hub,
            ClientMsg::Claim { position_ms: 0, entry: None, speed: Speed::default() },
            2_000 + i64::try_from(i).unwrap(),
        );
    }
    assert_eq!(desk.drain().len(), OUTBOX, "everything up to the full outbox");
    assert!(matches!(desk.rx.try_recv(), Err(mpsc::error::TryRecvError::Disconnected)));
}

#[test]
fn clients_from_before_epochs_still_work() {
    let hub = Hub::new();
    let (mut old, mut desk) = (Client::join(&hub, "old phone", 0), Client::join(&hub, "desk", 0));
    let state = |playing| ClientMsg::State {
        epoch: None,
        playing,
        position_ms: 0,
        entry: None,
        volume: None,
        speed: Speed::default(),
    };
    old.say(&hub, state(true), 1);
    assert_eq!(view(&hub, 1).active, Some(old.id), "playing takes over");
    old.drain();
    old.pick(&hub, &desk, 2);
    let epoch = desk.started();
    desk.say(&hub, ClientMsg::Ack { epoch }, 3);
    desk.report(&hub, epoch, true, 0, 3);
    assert!(old.stopped());
    desk.pick(&hub, &old, 4);
    old.started();
    old.say(&hub, state(true), 5);
    assert_eq!(view(&hub, 5).active, Some(old.id), "its first report answers the handoff");
}

#[test]
fn clients_cannot_send_start_or_stop() {
    let forged = r#"{"type":"command","target":null,"command":{"kind":"start","position_ms":0,"play":true}}"#;
    assert!(serde_json::from_str::<ClientMsg>(forged).is_err());
    let ok = r#"{"type":"command","target":3,"command":{"kind":"seek","position_ms":9000}}"#;
    assert_eq!(
        serde_json::from_str::<ClientMsg>(ok).unwrap(),
        ClientMsg::Command { target: Some(EndpointId(3)), command: Remote::Seek { position_ms: 9000, entry: None } }
    );
}

/// The exact bytes: `kind` once. A tagged `Remote` variant wrote it twice
/// (`{"kind":"remote","kind":"pause"}`), which lenient parsers hide and strict ones reject.
#[test]
fn relayed_commands_carry_one_kind() {
    let json = |c: Command| serde_json::to_string(&c).unwrap();
    assert_eq!(
        json(Command::Remote(Remote::Seek { position_ms: 5, entry: None })),
        r#"{"kind":"seek","position_ms":5}"#
    );
    assert_eq!(json(Command::Handoff(Handoff::Stop { epoch: Epoch(2) })), r#"{"kind":"stop","epoch":2}"#);
    let start = Command::Handoff(Handoff::Start { epoch: Epoch(3), position_ms: 7, play: false });
    assert_eq!(json(start), r#"{"kind":"start","epoch":3,"position_ms":7,"play":false}"#);
}

/// A song picked on the desk for the phone that is paused: the phone has the queue before it is told to play.
#[test]
fn a_song_picked_for_the_player_comes_with_the_queue() {
    use chorus_domain::queue::{Queue, QueueOp};
    let hub = Hub::new();
    let (mut phone, mut desk, epoch) = phone_plays(&hub);
    phone.report(&hub, epoch, false, 9_000, 2_000);
    desk.drain();
    phone.drain();
    let edited = |songs: u128| {
        let mut q = Queue::default();
        let tracks = (1..=songs).map(Uid::from_u128).collect();
        q.apply(QueueOp::Replace { tracks, start: 0 }).unwrap();
        let (entries, current) = (q.entries(), q.current());
        QueueDto { version: q.version(), entries, current, repeat: q.repeat(), position_ms: 0, state: None }
    };
    let queue = edited(2);
    let entry = queue.current.unwrap();
    hub.edited(U, queue.clone(), true);
    let told = ConnectOut::Queue { queue: Box::new(queue.clone()) };
    let order = ConnectOut::Command { from: phone.id, command: Command::Remote(Remote::PlayEntry { entry }) };
    assert_eq!(phone.drain(), [told.clone(), order.clone()]);
    assert_eq!(desk.drain(), [told], "the desk shows it and plays nothing");
    hub.edited(U, queue, false);
    assert_eq!(phone.commands(), [], "an edit that picks nothing");
    hub.edited(U, edited(501), true);
    assert_eq!(phone.drain(), [order], "a long queue is read, not sent");
}

/// The phone changes networks just as a song is picked for it: it starts when it is back.
#[test]
fn a_song_picked_for_a_player_that_is_away_waits_for_it() {
    use chorus_domain::queue::{Queue, QueueOp};
    let hub = Hub::new();
    let (phone, desk, _) = phone_plays(&hub);
    let mut q = Queue::default();
    let mut edited = |op| {
        q.apply(op).unwrap();
        let (entries, current) = (q.entries(), q.current());
        QueueDto { version: q.version(), entries, current, repeat: q.repeat(), position_ms: 0, state: None }
    };
    let queue = edited(QueueOp::Replace { tracks: vec![Uid::from_u128(1), Uid::from_u128(2)], start: 0 });
    let (first, second) = (queue.entries[0].id, queue.entries[1].id);
    let play = |entry| Command::Remote(Remote::PlayEntry { entry });

    hub.leave(U, phone.conn, Departure::Lost, UnixMs(5_000));
    hub.edited(U, queue, true);
    let mut again = Client::join_quietly(&hub, "phone", 6_000);
    assert_eq!(again.commands(), [play(first)]);

    // Another song became current meanwhile: that one isn't started.
    hub.leave(U, again.conn, Departure::Lost, UnixMs(7_000));
    hub.edited(U, edited(QueueOp::Jump { entry: second }), true);
    hub.edited(U, edited(QueueOp::Jump { entry: first }), false);
    let mut again = Client::join_quietly(&hub, "phone", 8_000);
    assert_eq!(again.commands(), []);

    // The desk took over: the phone has nothing to start any more.
    hub.leave(U, again.conn, Departure::Lost, UnixMs(9_000));
    hub.edited(U, edited(QueueOp::Jump { entry: second }), true);
    desk.claim(&hub, 9_500);
    let mut again = Client::join_quietly(&hub, "phone", 10_000);
    assert_eq!(again.commands(), []);
}

/// A phone lost the network in the middle of a song, and another device went on to the next one: that one had the
/// first one's position when the phone was given up.
#[test]
fn a_lost_players_position_is_not_the_next_songs() {
    use chorus_domain::queue::{Queue, QueueOp};
    let hub = Hub::new();
    let (phone, _desk, epoch) = phone_plays(&hub);
    let mut q = Queue::default();
    q.apply(QueueOp::Replace { tracks: vec![Uid::from_u128(1), Uid::from_u128(2)], start: 0 }).unwrap();
    let at_first = ClientMsg::State {
        epoch: Some(epoch),
        playing: true,
        position_ms: 60_000,
        entry: q.current(),
        volume: None,
        speed: Speed::default(),
    };
    phone.say(&hub, at_first, 2_000);
    assert_eq!(hub.leave(U, phone.conn, Departure::Lost, UnixMs(5_000)).map(|s| s.ms), Some(63_000));
    let second = q.entries()[1].id;
    q.apply(QueueOp::Jump { entry: second }).unwrap();
    let (entries, current) = (q.entries(), q.current());
    let queue = QueueDto { version: q.version(), entries, current, repeat: q.repeat(), position_ms: 0, state: None };
    hub.edited(U, queue, false);
    assert_eq!(hub.tick(U, UnixMs(5_000 + GRACE_MS)).map(|s| s.ms), Some(0));
}

/// The store was busy (a scan writes) while the phone paused and the desk went on to the next song: the place in
/// the first song isn't written down as the next one's.
#[tokio::test]
async fn a_position_that_waited_is_not_written_on_the_next_song() {
    use chorus_domain::queue::{Queue, QueueOp};
    let (store, _dir) = chorus_store::testutil::store().await;
    let file = |n| {
        chorus_store::testutil::file(&format!("a/{n}.opus"), &format!("Song {n}"), n, chorus_domain::audio::Codec::Opus)
    };
    let mut tracks = Vec::new();
    for n in [1, 2] {
        let (_, track) = chorus_store::testutil::add_file(&store, &file(n)).await;
        tracks.push(store.track(track).await.unwrap().unwrap().uid);
    }
    let mut tx = store.write().await.unwrap();
    let name = chorus_domain::user::UserName::parse("owner").unwrap();
    let user = tx.create_user(&name, true).await.unwrap();
    let empty = Queue::default().version();
    let q = tx.edit_queue(user, empty, QueueOp::Replace { tracks, start: 0 }).await.unwrap().unwrap().queue;
    tx.commit().await.unwrap();

    let hub = Hub::new();
    let (phone, _desk, epoch) = phone_plays(&hub);
    let paused = |position_ms, entry, playing| ClientMsg::State {
        epoch: Some(epoch),
        playing,
        position_ms,
        entry: Some(entry),
        volume: None,
        speed: Speed::default(),
    };
    let (first, second) = (q.entries()[0].id, q.entries()[1].id);
    let svc = crate::Services::new(&store);
    let written = async |ms| {
        for _ in 0..200 {
            if store.queue(user).await.unwrap().position_ms == ms {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        false
    };

    phone.say(&hub, paused(60_000, first, true), 2_000);
    // The writer is taken: what the phone says now waits for it.
    let mut tx = store.write().await.unwrap();
    let save = phone.say(&hub, paused(61_000, first, false), 3_000);
    assert!(save.is_some());
    hub.save_later(svc, user, save);
    tx.edit_queue(user, q.version(), QueueOp::Jump { entry: second }).await.unwrap().unwrap();
    tx.commit().await.unwrap();
    assert!(!written(61_000).await, "the second song doesn't start at the first one's minute");

    phone.say(&hub, paused(5_000, second, true), 4_000);
    let save = phone.say(&hub, paused(6_000, second, false), 5_000);
    hub.save_later(svc, user, save);
    assert!(written(6_000).await);
}

/// What a client says wrongly is cut to what exists: a position is counted on from, a volume reaches a player.
#[test]
fn a_place_and_a_volume_that_cannot_be_are_cut() {
    let hub = Hub::new();
    let mut a = Client::join(&hub, "a", 0);
    let claim = ClientMsg::Claim { position_ms: u64::MAX, entry: None, speed: Speed::of_percent(400) };
    assert_eq!(a.say(&hub, claim, 1_000).unwrap().ms, LONGEST_SONG.0);
    let mut late = Client::join_quietly(&hub, "b", 11_000);
    let player = |m| if let ConnectOut::Player(p) = m { Some(p.position_ms) } else { None };
    assert_eq!(late.drain().into_iter().find_map(player), Some(LONGEST_SONG.0 + 40_000));
    let command = Remote::Volume { percent: 255 };
    late.say(&hub, ClientMsg::Command { target: None, command }, 12_000);
    assert_eq!(a.commands(), [Command::Remote(Remote::Volume { percent: 100 })]);
}
