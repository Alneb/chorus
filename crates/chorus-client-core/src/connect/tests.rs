//! What the link makes of a connection's messages, without a server.

use chorus_domain::id::TrackUid;
use chorus_domain::queue::QueueOp;
use chorus_wire::connect::Presence;

use super::*;
use crate::audio::Source;
use crate::audio::fake::{FakeControl, fake};
use crate::clock::ManualClock;
use crate::outbox::PlayEventRecord;
use crate::player::{self, BoxFuture, EventSink, Playable, PlayerParts, TrackSource, Transport};

#[derive(Debug)]
struct Songs;

impl TrackSource for Songs {
    fn source(&self, track: TrackUid) -> BoxFuture<'static, Result<Playable, String>> {
        let source = Source::Url(track.to_string().into());
        let sound = crate::audio::sound::TrackSound::default();
        Box::pin(async move { Ok(Playable { source, streamed: false, duration: None, sound }) })
    }
}

impl EventSink for Songs {
    fn record(&self, _: PlayEventRecord) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

struct Rig {
    link: Link,
    clock: ManualClock,
    snaps: watch::Receiver<Snapshot>,
    _ctl: FakeControl,
}

/// A link that is not connected; its player has two songs, and plays nothing yet.
async fn rig() -> Rig {
    let clock = ManualClock::new(UnixMs(1_800_000_000_000));
    let (backend, ctl, backend_events) = fake(Arc::new(clock.clone()));
    let (player, snaps, _task) = player::spawn(PlayerParts {
        backend: Box::new(backend),
        backend_events,
        source: Arc::new(Songs),
        sink: Arc::new(Songs),
        clock: Arc::new(clock.clone()),
        queue_remote: None,
        pending: None,
    });
    let tracks = vec![TrackUid::from_u128(1), TrackUid::from_u128(2)];
    player.send(Command::Edit(QueueOp::Append { tracks })).await.unwrap();
    let parts = ConnectParts {
        // Nobody listens there.
        api: Api::new("http://127.0.0.1:9", "key".into()).unwrap(),
        name: "phone".into(),
        player,
        snapshots: snaps.clone(),
        wake_sync: Arc::new(Notify::new()),
        clock: Arc::new(clock.clone()),
        pushes: broadcast::channel(16).0,
    };
    let link = Link::new(parts, watch::channel(ConnectView::default()).0, mpsc::unbounded_channel().0);
    Rig { link, clock, snaps, _ctl: ctl }
}

impl Rig {
    async fn told(&mut self, out: ConnectOut) {
        assert!(self.link.push(Push::Connect(out)).await.is_ok());
    }

    async fn until(&mut self, transport: Transport) {
        let got = tokio::time::timeout(Duration::from_secs(2), self.snaps.wait_for(|s| s.transport == transport)).await;
        assert!(matches!(got, Ok(Ok(_))), "never {transport:?}");
    }

    fn transport(&self) -> Transport {
        self.snaps.borrow().transport
    }
}

fn device(id: u64, presence: Presence) -> EndpointView {
    EndpointView { id: EndpointId(id), name: id.to_string(), device: None, can_play: true, presence }
}

/// Between two networks the paused phone was told of itself as of another device, and let go of its song: play
/// began it from the start.
#[tokio::test]
async fn a_paused_song_stays_when_the_connection_is_made_anew() {
    let mut r = rig().await;
    r.link.parts.player.send(Command::Play).await.unwrap();
    r.until(Transport::Playing).await;
    r.clock.advance(Duration::from_secs(20));
    r.link.parts.player.send(Command::Pause).await.unwrap();
    r.link.seat = Seat::Player(Epoch(5));
    r.link.view.send_modify(|v| v.endpoint = Some(EndpointId(7)));
    let player = PlayerView {
        active: Some(EndpointId(7)),
        position_ms: 20_000,
        entry: r.snaps.borrow().queue.current(),
        epoch: Epoch(5),
        ..PlayerView::default()
    };

    r.link.opened();
    // To a connection nobody has named yet.
    r.told(ConnectOut::Welcome { endpoint: EndpointId(9) }).await;
    r.told(ConnectOut::Devices { endpoints: vec![device(7, Presence::Reconnecting)] }).await;
    r.told(ConnectOut::Player(player)).await;
    assert_eq!(r.transport(), Transport::Paused);
    assert!(!r.link.view.borrow().other_active());
    // Its name came.
    r.told(ConnectOut::Welcome { endpoint: EndpointId(7) }).await;
    r.told(ConnectOut::Player(player)).await;
    r.told(ConnectOut::Devices { endpoints: vec![device(7, Presence::Online)] }).await;
    assert!(r.link.view.borrow().active_here());
    assert_eq!(r.link.seat, Seat::Player(Epoch(5)));
    let s = r.snaps.borrow().clone();
    assert_eq!((s.transport, s.position), (Transport::Paused, Position(20_000)));
}

/// "Play here" pressed as the app opens did nothing: the server hadn't said yet who we are.
#[tokio::test]
async fn what_is_asked_before_the_server_knows_us_waits_for_that() {
    let mut r = rig().await;
    r.link.opened();
    assert!(matches!(r.link.asked(Ask::PlayHere).await, Ok(None)));
    let other = PlayerView {
        active: Some(EndpointId(8)),
        playing: true,
        position_ms: 30_000,
        epoch: Epoch(3),
        ..PlayerView::default()
    };
    r.told(ConnectOut::Welcome { endpoint: EndpointId(9) }).await;
    r.told(ConnectOut::Devices { endpoints: vec![device(8, Presence::Online)] }).await;
    r.told(ConnectOut::Player(other)).await;
    assert!(r.link.meeting.is_some());
    r.told(ConnectOut::Devices { endpoints: vec![device(8, Presence::Online), device(9, Presence::Online)] }).await;
    assert!(r.link.meeting.is_none() && r.link.view.borrow().other_active());
    assert_eq!(std::mem::take(&mut r.link.early), [Ask::PlayHere]);
    let sent = r.link.asked(Ask::PlayHere).await.ok().flatten();
    let transfer = ClientMsg::Transfer { to: EndpointId(9), play: true, position_ms: Some(30_000) };
    assert_eq!(sent, Some(frame(&transfer)));
}

/// A phone that slept for an hour finds its connection dead: what played then isn't shown as playing now.
#[tokio::test]
async fn a_connection_that_broke_is_no_word_from_the_server() {
    let mut r = rig().await;
    r.link.opened();
    r.clock.advance(Duration::from_secs(3_600));
    assert!(r.link.received(None).await.is_err());
    assert!(r.link.unheard());
    assert!(r.link.received(Some(Ok(Message::Ping(Vec::new().into())))).await.is_ok());
    assert!(!r.link.unheard());
}

/// The queue asked for on one connection came on the next: the music another device plays by then was taken over.
#[tokio::test]
async fn a_song_picked_for_us_on_a_connection_that_is_gone_does_not_begin() {
    let mut r = rig().await;
    let nothing = || Err(Failure::Away(crate::line::Why::NoAnswer));
    r.link.opened();
    let then = Then::Play { on: r.link.connection };
    r.link.opened();
    assert!(r.link.queue_came(then, nothing()).await.is_ok());
    assert_eq!(r.transport(), Transport::Idle);
    let now = Then::Play { on: r.link.connection };
    assert!(r.link.queue_came(now, nothing()).await.is_ok());
    r.until(Transport::Playing).await;
}
