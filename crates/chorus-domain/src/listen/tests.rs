use proptest::prelude::*;

use super::*;

#[test]
fn huge_heard_times_and_implausible_times_are_handled() {
    // Review (session 004, night): `heard * 2` overflowed (a panic in debug builds) for a
    // play whose client sent extreme wall-clock times.
    assert!(counts_as_listen(HeardMs(u64::MAX), Some(DurationMs(200_000))));
    assert_eq!(listens_in(HeardMs(u64::MAX), Some(DurationMs(200_000))), MAX_LISTENS_PER_PLAY);
    let now = UnixMs(1_800_000_000_000);
    assert_eq!(check_listen_time(UnixMs(1_700_000_000_000), now), Ok(()));
    assert_eq!(check_listen_time(UnixMs(LISTEN_MINIMUM_MS), now), Ok(()));
    assert_eq!(check_listen_time(UnixMs(LISTEN_MINIMUM_MS - 1), now), Err(ImplausibleTime::TooOld));
    assert_eq!(check_listen_time(UnixMs(0), now), Err(ImplausibleTime::TooOld));
    assert_eq!(check_listen_time(UnixMs(now.0 + MAX_FUTURE_MS), now), Ok(()));
    assert_eq!(check_listen_time(UnixMs(now.0 + MAX_FUTURE_MS + 1), now), Err(ImplausibleTime::TooNew));
    assert_eq!(check_listen_time(UnixMs(i64::MAX), UnixMs(i64::MAX)), Ok(()));
}

#[test]
fn imported_plays_count_by_the_same_rule_or_wait_for_a_length() {
    let min = |m: u64| DurationMs(m * 60_000);
    assert_eq!(judge_imported(min(4), None), ImportedPlay::Listen);
    assert_eq!(judge_imported(DurationMs(30_000), None), ImportedPlay::Listen);
    assert_eq!(judge_imported(DurationMs(29_999), None), ImportedPlay::NotAListen);
    assert_eq!(judge_imported(min(3), Some(min(4))), ImportedPlay::Listen, "3 of 4 minutes, ended with next");
    assert_eq!(judge_imported(DurationMs(20_000), Some(min(4))), ImportedPlay::NotAListen);
    assert_eq!(judge_imported(DurationMs(29_000), Some(DurationMs(29_000))), ImportedPlay::NotAListen);
}
use crate::id::Id;

fn at(ms: u64) -> Position {
    Position(ms)
}

fn play() -> PlayId {
    PlayId::parse("6f1c2b1e-9a51-4d8e-9a43-1f0c7b2e5d10").unwrap()
}

fn ev(seq: u32, wall: i64, kind: PlayEventKind) -> PlayEvent {
    PlayEvent { device: Id::from_raw(1), play: play(), seq: EventSeq(seq), at: UnixMs(wall), kind }
}

#[test]
fn seeking_forward_is_not_heard() {
    let mut acc = PlayAccumulator::new();
    acc.push(PlayEventKind::Started { at: at(0) }, UnixMs(0));
    acc.push(PlayEventKind::Seeked { from: at(10_000), to: at(230_000) }, UnixMs(10_000));
    acc.push(PlayEventKind::Ended { at: at(240_000), reason: EndReason::Completed }, UnixMs(20_000));
    assert_eq!(acc.heard().get(), 20_000);
    assert!(!counts_as_listen(acc.heard(), Some(DurationMs(240_000))));
}

/// The plays of a 9:57 song that moved to a second browser tab at 5:42 and back again.
#[test]
fn a_song_handed_to_another_device_is_one_playthrough() {
    let play = |events: &[(i64, PlayEventKind)]| -> Vec<PlayEvent> {
        let id = PlayId::parse("0b6b1f4e-2f0e-4d7e-b8f7-2b1f0a4f5c11").unwrap();
        events
            .iter()
            .zip(0..)
            .map(|(&(t, kind), seq)| PlayEvent {
                device: Id::from_raw(1),
                play: id,
                seq: EventSeq(seq),
                at: UnixMs(t),
                kind,
            })
            .collect()
    };
    let at = Position;
    let first = play(&[
        (64_531, PlayEventKind::Started { at: at(0) }),
        (409_940, PlayEventKind::Paused { at: at(342_668) }),
        (415_085, PlayEventKind::Ended { at: at(342_668), reason: EndReason::Skipped }),
    ]);
    let second = play(&[
        (409_887, PlayEventKind::Started { at: at(342_547) }),
        (415_089, PlayEventKind::Paused { at: at(347_233) }),
    ]);
    let third = play(&[
        (415_086, PlayEventKind::Started { at: at(347_550) }),
        (672_546, PlayEventKind::Ended { at: at(597_780), reason: EndReason::Completed }),
    ]);
    assert!(continues(&first, &second) && continues(&second, &third));
    assert!(!continues(&second, &first), "the first began before the second");
    // Known before the other device's pause arrived.
    assert!(continues(&first[..1], &second));
    // From the start again, from elsewhere in the song, after the end, or days later: not.
    let again = |t: i64, p: u64| play(&[(t, PlayEventKind::Started { at: at(p) })]);
    assert!(!continues(&first, &again(415_100, 0)));
    assert!(!continues(&first, &again(415_100, 60_000)));
    assert!(!continues(&third, &again(672_600, 597_000)));
    assert!(!continues(&first, &again(415_085 + HANDOVER_WITHIN_MS + 1, 342_668)));
}

#[test]
fn pauses_add_nothing_and_half_the_track_counts() {
    let mut acc = PlayAccumulator::new();
    acc.push(PlayEventKind::Started { at: at(0) }, UnixMs(0));
    acc.push(PlayEventKind::Paused { at: at(60_000) }, UnixMs(60_000));
    acc.push(PlayEventKind::Resumed { at: at(60_000) }, UnixMs(600_000)); // a long pause
    acc.push(PlayEventKind::Ended { at: at(100_000), reason: EndReason::Skipped }, UnixMs(640_000));
    assert_eq!(acc.heard().get(), 100_000);
    assert!(counts_as_listen(acc.heard(), Some(DurationMs(200_000))));
    assert_eq!(acc.ended(), Some(EndReason::Skipped));
}

#[test]
fn a_client_cannot_over_report_position() {
    let mut acc = PlayAccumulator::new();
    acc.push(PlayEventKind::Started { at: at(0) }, UnixMs(0));
    acc.push(PlayEventKind::Ended { at: at(300_000), reason: EndReason::Completed }, UnixMs(5_000));
    assert_eq!(acc.heard().get(), 5_000 + JITTER_SLACK_MS);
}

#[test]
fn the_rule() {
    assert!(!counts_as_listen(HeardMs(29_000), Some(DurationMs(29_000))));
    assert!(counts_as_listen(HeardMs(ALWAYS_COUNTS), Some(DurationMs(3_600_000))));
    assert!(!counts_as_listen(HeardMs(100_000), None));
}

#[test]
fn a_looped_track_splits_but_one_straight_play_does_not() {
    let len = Some(DurationMs(200_000));
    assert_eq!(listens_in(HeardMs(99_999), len), 0);
    assert_eq!(listens_in(HeardMs(100_000), len), 1);
    // One straight play plus clock slack: still one.
    assert_eq!(listens_in(HeardMs(200_000 + JITTER_SLACK_MS * 3), len), 1);
    // Twice and a half: three (the half passes the rule by itself).
    assert_eq!(listens_in(HeardMs(500_000), len), 3);
    assert_eq!(listens_in(HeardMs(u64::MAX / 2), Some(DurationMs(31_000))), MAX_LISTENS_PER_PLAY);
    // A one-hour mix heard for 4 minutes: one; unknown length never splits.
    assert_eq!(listens_in(HeardMs(ALWAYS_COUNTS), Some(DurationMs(3_600_000))), 1);
    assert_eq!(listens_in(HeardMs(3_600_000), None), 1);
}

#[test]
fn judge_orders_by_seq_and_ignores_resent_events() {
    let events = [
        ev(2, 150_000, PlayEventKind::Ended { at: at(150_000), reason: EndReason::Completed }),
        ev(0, 0, PlayEventKind::Started { at: at(0) }),
        ev(1, 50_000, PlayEventKind::Paused { at: at(50_000) }),
        ev(1, 50_000, PlayEventKind::Paused { at: at(50_000) }),
    ];
    let v = judge(&events, Some(DurationMs(150_000)));
    // Paused at 50 s and never resumed: the end adds nothing.
    assert_eq!(v.heard.get(), 50_000);
    assert_eq!(v.listens, 0);
    assert_eq!(v.ended, Some(EndReason::Completed));
    assert_eq!(v.started_at, Some(UnixMs(0)));
    assert_eq!(split_listen_at(UnixMs(10), 2, Some(DurationMs(5))), UnixMs(20));
}

#[test]
fn messy_key_ignores_case_and_punctuation_but_not_words() {
    assert_eq!(MessyKey::of("Beyoncé", "Halo", None), MessyKey::of("BEYONCÉ", "halo", Some("")));
    assert_eq!(MessyKey::of("AC/DC", "Back in Black!", None), MessyKey::of("ac dc", "back in black", None));
    assert_ne!(MessyKey::of("AC/DC", "Back in Black", None), MessyKey::of("AC/DC", "Black in Back", None));
    assert_ne!(MessyKey::of("ab", "c", None), MessyKey::of("a", "bc", None));
    let k = MessyKey::of("a", "b", None);
    assert_eq!(MessyKey::from_stored(k.as_str()), Some(k));
    assert_eq!(MessyKey::from_stored("XYZ"), None);
}

#[test]
fn listen_text_is_trimmed_and_validated() {
    let t = ListenText::new("  Burial ", "Archangel", Some("  ")).unwrap();
    assert_eq!((t.artist(), t.title(), t.release()), ("Burial", "Archangel", None));
    assert_eq!(
        page_url(" https://music.youtube.com/watch?v=4IJI6soiQhI ").as_deref(),
        Some("https://music.youtube.com/watch?v=4IJI6soiQhI")
    );
    for bad in ["javascript:alert(1)", "https://", "https://me:pw@a.org/x", "file:///etc/passwd", "https://a.org/a b"] {
        assert_eq!(page_url(bad), None, "{bad}");
    }
    assert_eq!(ListenText::new(" ", "x", None), Err(ListenTextError::Blank("artist")));
    assert_eq!(ListenText::new("x", " \0", None), Err(ListenTextError::Blank("title")));
    assert_eq!(ListenText::new("x", &"y".repeat(MAX_TEXT + 1), None), Err(ListenTextError::TooLong("title")));
    assert_eq!(t.key(), MessyKey::of("burial", "archangel", None));
}

#[test]
fn origins_round_trip_through_their_columns() {
    let d = Id::from_raw(4);
    for o in [
        ListenOrigin::Played { device: d },
        ListenOrigin::External { client: d },
        ListenOrigin::Imported { source: ImportSource::LastFm },
    ] {
        assert_eq!(ListenOrigin::from_parts(o.kind(), o.device(), o.import_source()), Some(o));
    }
    assert_eq!(ListenOrigin::from_parts(OriginKind::Played, None, None), None);
    assert_eq!(ListenOrigin::from_parts(OriginKind::Imported, Some(d), Some(ImportSource::Maloja)), None);
}

#[test]
fn the_same_play_from_two_sources_is_one_listen() {
    let key = MessyKey::of("Burial", "Archangel", None);
    let other = MessyKey::of("Burial", "Archangel (Remastered)", None);
    let with_album = MessyKey::of("Burial", "Archangel", Some("Untrue"));
    let rec = Some(Id::from_raw(9));
    let pano = ListenOrigin::External { client: Id::from_raw(1) };
    let symfonium = ListenOrigin::External { client: Id::from_raw(2) };
    let len = Some(DurationMs(240_000));
    let first =
        ListenFacts { at: UnixMs(1_000_000), key: &key, title_key: &key, recording: rec, origin: pano, duration: len };
    // Symfonium stamped the end of the play; Pano the start; linked to the same recording.
    let second = ListenFacts {
        at: UnixMs(1_200_000),
        key: &other,
        title_key: &other,
        recording: rec,
        origin: symfonium,
        duration: len,
    };
    assert!(same_listen(&first, &second));
    // The same source 200 s apart played it twice.
    let again = ListenFacts { origin: pano, ..second };
    assert!(!same_listen(&first, &again));
    // Neither says how long the song is: as far apart as most songs are long, and no further.
    let bare = |at| ListenFacts { at: UnixMs(at), duration: None, ..second };
    assert!(same_listen(&ListenFacts { duration: None, ..first }, &bare(1_290_000)));
    assert!(!same_listen(&ListenFacts { duration: None, ..first }, &bare(1_310_000)));
    // Within 30 s, whoever sent it.
    let soon = ListenFacts { at: UnixMs(1_020_000), ..again };
    assert!(same_listen(&first, &soon));
    // Different things never merge.
    let unlike = ListenFacts { key: &other, title_key: &other, recording: None, ..soon };
    assert!(!same_listen(&first, &unlike));
    // The phone sent the album, Pano didn't: still one play.
    let phone = ListenFacts { key: &with_album, recording: None, origin: symfonium, ..first };
    assert!(same_listen(&ListenFacts { recording: None, ..first }, &phone));
}

#[test]
fn one_song_under_two_names_is_known() {
    assert!(named_alike("Two Minutes", "Two Minutes - 2015 Remaster"));
    assert!(named_alike("Two Minutes (feat. Somebody)", "Two minutes [Live]"));
    assert!(!named_alike("Two Minutes", "Three Minutes - 2015 Remaster"));
    assert!(!named_alike("(Intro)", " [Outro]"));
}

#[test]
fn a_tombstone_buries_only_the_same_text_within_the_window() {
    let key = MessyKey::of("Burial", "Archangel", Some("Untrue"));
    let bare = MessyKey::of("Burial", "Archangel", None);
    let other = MessyKey::of("Burial", "Near Dark", Some("Untrue"));
    let tomb = Tombstone { at: UnixMs(1_000_000), key: &key, title_key: &bare };
    let new = |at, key, title_key| ListenFacts {
        at: UnixMs(at),
        key,
        title_key,
        recording: None,
        origin: ListenOrigin::External { client: Id::from_raw(1) },
        duration: Some(DurationMs(240_000)),
    };
    assert!(buried(&tomb, &new(1_000_000, &key, &bare)), "the same listen again");
    assert!(buried(&tomb, &new(1_029_000, &bare, &bare)), "without the album, 29 s later");
    assert!(!buried(&tomb, &new(1_031_000, &key, &bare)), "a later play of the same song stays");
    assert!(!buried(&tomb, &new(1_000_000, &other, &other)), "another song at the same time stays");
}

fn kind() -> impl Strategy<Value = PlayEventKind> {
    let p = || (0_u64..600_000).prop_map(Position);
    prop_oneof![
        p().prop_map(|at| PlayEventKind::Started { at }),
        p().prop_map(|at| PlayEventKind::Paused { at }),
        p().prop_map(|at| PlayEventKind::Resumed { at }),
        (p(), p()).prop_map(|(from, to)| PlayEventKind::Seeked { from, to }),
        p().prop_map(|at| PlayEventKind::Ended { at, reason: EndReason::Completed }),
    ]
}

/// A play: events with increasing seqs and non-decreasing wall times.
fn events() -> impl Strategy<Value = Vec<PlayEvent>> {
    prop::collection::vec((kind(), 0_i64..120_000), 0..24).prop_map(|v| {
        let mut wall = 0;
        v.into_iter()
            .zip(0_u32..)
            .map(|((k, gap), seq)| {
                wall += gap;
                ev(seq, wall, k)
            })
            .collect()
    })
}

proptest! {
    #[test]
    fn heard_never_exceeds_wall_time(evs in events()) {
        let v = judge(&evs, Some(DurationMs(200_000)));
        let wall = evs.last().map_or(0, |e| e.at.0) - evs.first().map_or(0, |e| e.at.0);
        let spans = u64::try_from(evs.len()).unwrap();
        prop_assert!(v.heard.get() <= u64::try_from(wall).unwrap() + JITTER_SLACK_MS * spans);
    }

    #[test]
    fn order_and_resends_do_not_matter((evs, shuffled) in events().prop_flat_map(|evs| {
        let mut all = evs.clone();
        all.extend(evs.iter().copied().filter(|e| e.seq.0 % 3 == 0)); // resent ones
        (Just(evs), Just(all).prop_shuffle())
    })) {
        prop_assert_eq!(judge(&shuffled, None), judge(&evs, None));
    }

    #[test]
    fn a_pause_never_adds_heard_time(evs in events(), pause in 0_u64..10_000_000) {
        // Insert a pause/resume pair at the same position, with a long wall-clock gap, after
        // every start or resume: the heard time is exactly the same.
        let base = judge(&evs, None).heard;
        let mut longer = Vec::new();
        let mut shift = 0_i64;
        let mut seq = 0;
        for e in &evs {
            longer.push(PlayEvent { seq: EventSeq(seq), at: UnixMs(e.at.0 + shift), ..*e });
            seq += 1;
            let pos = match e.kind {
                PlayEventKind::Started { at } | PlayEventKind::Resumed { at } => Some(at),
                _ => None,
            };
            if let Some(p) = pos {
                longer.push(ev(seq, e.at.0 + shift, PlayEventKind::Paused { at: p }));
                shift += i64::try_from(pause).unwrap();
                longer.push(ev(seq + 1, e.at.0 + shift, PlayEventKind::Resumed { at: p }));
                seq += 2;
            }
        }
        prop_assert_eq!(judge(&longer, None).heard, base);
    }

    #[test]
    fn short_tracks_never_count_and_more_heard_never_counts_less(h in 0_u64..10_000_000, more in 0_u64..1_000_000, len in 1_u64..2_000_000) {
        let track = Some(DurationMs(len));
        if len <= MIN_TRACK.0 {
            prop_assert_eq!(listens_in(HeardMs(h), track), 0);
        }
        prop_assert!(listens_in(HeardMs(h + more), track) >= listens_in(HeardMs(h), track));
        prop_assert_eq!(listens_in(HeardMs(h), track) > 0, counts_as_listen(HeardMs(h), track));
    }
}
