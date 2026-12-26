use super::*;

const SONGS_EACH: usize = 6;

/// A start (0), ten near artists of its genre (1-10), ten near ones of another (11-20), ten far ones that
/// only the last group is near to (21-30). Odd artists are known.
fn world() -> World {
    let artist = |i: usize| Around {
        name: format!("artist {i}"),
        genres: vec![
            if i <= 10 {
                "folk rock"
            } else if i <= 20 {
                "ska punk"
            } else {
                "synthwave"
            }
            .to_owned(),
        ],
        liked: 0.5,
        ..Around::default()
    };
    let artists: Vec<Around> = (0..=30).map(artist).collect();
    let mut near = HashMap::new();
    let mut join = |a: usize, b: usize, n: f64| {
        near.insert((a, b), n);
        near.insert((b, a), n);
    };
    for b in 1..=20 {
        join(0, b, if b <= 10 { 0.9 } else { 0.7 });
        for c in b + 1..=20 {
            join(b, c, 0.6);
        }
    }
    for far in 21..=30 {
        for b in 11..=20 {
            join(b, far, 0.8);
        }
    }
    let song = |i: usize| Song {
        artist: i / SONGS_EACH,
        known: if (i / SONGS_EACH) % 2 == 1 || i < SONGS_EACH { Known::Often } else { Known::New },
        weight: 1.0,
        name: i as u64,
    };
    World {
        songs: (0..artists.len() * SONGS_EACH).map(song).collect(),
        artists,
        near,
        start: vec![0],
        moved: BTreeMap::new(),
    }
}

/// Plays `n` songs; `went` says how each goes, by its artist.
fn play(w: &World, c: Controls, n: usize, seed: u64, went: impl Fn(usize) -> Went) -> Vec<Step> {
    let mut past = vec![Step { song: 0, back: false, went: Went::Heard }];
    let mut keep: Vec<Pick> = Vec::new();
    while past.len() < n {
        keep = plan(w, c, &past, &keep, SHOWN, seed);
        let next = keep.remove(0);
        keep.truncate(FIXED);
        past.push(Step { song: next.song, back: next.back, went: went(w.songs[next.song].artist) });
    }
    past
}

fn artists(w: &World, past: &[Step]) -> Vec<usize> {
    past.iter().map(|s| w.songs[s.song].artist).collect()
}

#[expect(clippy::cast_precision_loss, reason = "small counts")]
fn share(of: &[usize], what: impl Fn(usize) -> bool) -> f64 {
    of.iter().filter(|a| what(**a)).count() as f64 / of.len().max(1) as f64
}

fn mean(of: impl Iterator<Item = f64>) -> f64 {
    let all: Vec<f64> = of.collect();
    all.iter().sum::<f64>() / count(all.len())
}

#[test]
fn the_next_songs_stay_whatever_is_said_of_the_playing_one() {
    let w = world();
    let past = play(&w, Controls::default(), 6, 7, |_| Went::Heard);
    let before = plan(&w, Controls::default(), &past, &[], SHOWN, 7);
    let mut skipped = past;
    skipped.last_mut().unwrap().went = Went::Skipped;
    let after = plan(&w, Controls::default(), &skipped, &before[..FIXED], SHOWN, 7);
    assert_eq!(after[..FIXED], before[..FIXED]);
    assert_eq!(after.len(), SHOWN);
}

#[test]
fn the_same_radio_gives_the_same_plan_and_another_one_differs() {
    let w = world();
    let past = play(&w, Controls::default(), 6, 7, |_| Went::Heard);
    let of = |seed| plan(&w, Controls::default(), &past, &[], SHOWN, seed);
    assert_eq!(of(7), of(7));
    assert_ne!(of(7), of(8));
}

/// A song played meanwhile, or a new one, moves the others to another place in the world.
#[test]
fn where_a_song_stands_in_the_world_changes_nothing() {
    let w = world();
    let mut moved = world();
    moved.songs.insert(0, Song { artist: 30, known: Known::New, weight: 0.0, name: 9999 });
    for seed in 0..10 {
        let names = |w: &World, first: usize| -> Vec<u64> {
            let past = [Step { song: first, back: false, went: Went::Heard }];
            let picks = plan(w, Controls::default(), &past, &[], SHOWN, seed);
            picks.iter().map(|p| w.songs[p.song].name).collect()
        };
        assert_eq!(names(&w, 0), names(&moved, 1), "seed {seed}");
    }
}

#[test]
fn a_song_that_left_the_world_keeps_its_place_in_the_radio() {
    let gone = Step { song: usize::MAX, back: false, went: Went::Heard };
    let past = [Step { song: 0, ..gone }, gone, gone, gone, gone, gone, gone];
    for seed in 0..10 {
        let next = plan(&world(), Controls::default(), &past, &[], 1, seed);
        assert!(next[0].back, "six played since the start's artist, who is due: seed {seed}");
    }
}

/// With eight artists or fewer all of them were resting after a while, and the radio fell silent.
#[test]
fn a_radio_among_few_artists_goes_on() {
    let mut w = world();
    for s in w.songs.iter_mut().filter(|s| s.artist > 5) {
        s.weight = 0.0;
    }
    for seed in 0..10 {
        let who = artists(&w, &play(&w, Controls::default(), 20, seed, |_| Went::Heard));
        assert_eq!(who.len(), 20);
        assert!(who.windows(2).all(|two| two[0] != two[1]), "nobody twice in a row: {who:?}");
    }
}

#[test]
fn no_song_twice_and_an_artist_rests() {
    let w = world();
    for seed in 0..10 {
        let past = play(&w, Controls::default(), 40, seed, |_| Went::Heard);
        let songs: HashSet<usize> = past.iter().map(|s| s.song).collect();
        assert_eq!(songs.len(), past.len());
        let who = artists(&w, &past);
        for (i, a) in who.iter().enumerate().filter(|(_, a)| **a != 0) {
            assert!(!who[i.saturating_sub(RESTS - 1)..i].contains(a), "{a} again too soon: {who:?}");
        }
    }
}

#[test]
fn the_start_comes_back_after_three_to_six_others_and_not_by_the_clock() {
    let w = world();
    let mut gaps = BTreeSet::new();
    for seed in 0..20 {
        let who = artists(&w, &play(&w, Controls::default(), 24, seed, |_| Went::Heard));
        let at: Vec<usize> = (0..who.len()).filter(|i| who[*i] == 0).collect();
        assert!(at.len() >= 3, "{who:?}");
        gaps.extend(at.windows(2).map(|p| p[1] - p[0] - 1));
    }
    assert!(gaps.iter().all(|g| (3..=6).contains(g)) && gaps.len() >= 3, "{gaps:?}");
}

#[test]
fn another_recording_of_a_song_is_not_another_song() {
    let of = |title| Song::called(title, "Farol Y Mú");
    assert_eq!(of("Topic - Cuento los trenes (feat. Lia)"), of("Cuento los Trenes - Remastered"));
    assert_eq!(of("La casa del vento - subtitulos español"), of("La casa del vento"));
    assert_eq!(of("Farol y Mu · Molinillo"), of("Molinillo"));
    assert_eq!(of("Molinillo - Farol y Mu"), of("Molinillo"));
    assert_ne!(of("Farol y Mu - Molinillo"), of("Farol y Mu - Escalera"));
    assert_ne!(of("Farol y Mú"), of("Molinillo"), "a song called like the band");
    assert_ne!(of("Spanish Bombs"), of("London Calling"));
    assert_ne!(of("(I Can't Get No) Satisfaction"), of("(What's the Story) Morning Glory"));
    let mut w = world();
    for s in &mut w.songs {
        s.name = s.artist as u64;
    }
    // One song of each artist: the start's too, so it doesn't come back.
    let played = artists(&w, &play(&w, Controls::default(), 12, 3, |_| Went::Heard));
    let each: HashSet<usize> = played.iter().copied().collect();
    assert_eq!(each.len(), played.len());
}

#[test]
fn a_song_itself_comes_before_its_other_takes_and_talk_about_it() {
    let [song, stage, talk] = ["Pasarela", "Pasarela (en directo)", "PASARELA [REACCION]"].map(Song::plain);
    assert!(song > stage && stage > talk && talk > 0.0, "{song} {stage} {talk}");
}

#[test]
fn it_opens_slowly_and_the_control_says_how_far() {
    let w = world();
    let far = |wander: u8, part: std::ops::Range<usize>| {
        let c = Controls { wander, ..Controls::default() };
        mean((0..20).map(|s| {
            let who = artists(&w, &play(&w, c, 30, s, |_| Went::Heard));
            share(&who[part.clone()], |a| a > 20)
        }))
    };
    let (early, late) = (far(35, 1..8), far(35, 20..30));
    assert!(early < 0.1 && early <= late, "{early} {late}");
    assert!(far(100, 10..30) > far(0, 10..30) + 0.15, "{} {}", far(100, 10..30), far(0, 10..30));
}

#[test]
fn one_skip_makes_an_artist_rarer_and_never_hides_them() {
    let with = |lean: f64| {
        let mut w = world();
        w.artists[1].lean = lean;
        mean((0..150).map(|s| {
            let who = artists(&w, &play(&w, Controls::default(), 12, s, |_| Went::Heard));
            share(&[usize::from(who.contains(&1))], |x| x == 1)
        }))
    };
    let (usual, once, always) = (with(0.0), with(-1.0), with(-3.0));
    assert!(once < usual && once > usual * 0.5, "{usual} {once}");
    assert!(always > 0.0 && always < once, "{once} {always}");
}

#[test]
fn a_genre_speaks_only_after_several_artists_and_against_the_rest() {
    let w = world();
    let step = |artist: usize, went| Step { song: artist * SONGS_EACH, back: false, went };
    assert!(genres(&w, &[step(11, Went::Skipped), step(1, Went::Heard)]).is_empty());
    let mut past: Vec<Step> = (1..6).map(|a| step(a, Went::Heard)).collect();
    past.extend((11..15).map(|a| step(a, Went::Skipped)));
    let said = genres(&w, &past);
    assert!(said["ska punk"].lean < -0.2 && said["folk rock"].lean > 0.1, "{said:?}");
    // Skipping half of everything is no word against any genre.
    let half: Vec<Step> = [1, 2, 3, 4, 11, 12, 13, 14]
        .into_iter()
        .map(|a| step(a, if a % 2 == 0 { Went::Heard } else { Went::Skipped }))
        .collect();
    assert!(genres(&w, &half).values().all(|g| g.lean.abs() < 0.05), "{:?}", genres(&w, &half));
}

/// Skipping one artist and their genre every time, or hearing them all, moves them by a factor of two at most.
#[test]
fn what_is_learned_hides_nobody_and_drowns_nobody() {
    let weight = |went: Went, lean: f64| {
        let mut w = world();
        let past: Vec<Step> = (1..21)
            .filter(|a| *a != 12)
            .map(|a| Step { song: a * SONGS_EACH, back: false, went: if a > 10 { went } else { Went::Heard } })
            .collect();
        w.artists[12].lean = lean;
        let genres = genres(&w, &past);
        let radio =
            Radio { world: &w, wander: 1.0, fresh: 0.5, language: 0.5, seed: 1, genres, heard: BTreeSet::new() };
        radio.artist(&radio.begin(), 12, 1.0, 0)
    };
    let usual = weight(Went::Open, 0.0);
    assert!(usual > 0.0);
    let (least, most) = (weight(Went::Skipped, -2.0), weight(Went::Loved, 2.0));
    assert!(least >= usual * 0.499 && least < usual, "{usual} {least}");
    assert!(most <= usual * 2.001 && most > usual, "{usual} {most}");
}

#[test]
fn who_skips_a_genre_hears_less_of_it() {
    let w = world();
    let ska = |went: fn(usize) -> Went| {
        mean((0..20).map(|s| {
            let who = artists(&w, &play(&w, Controls::default(), 30, s, went));
            share(&who[10..], |a| (11..=20).contains(&a))
        }))
    };
    let (kept, refused) = (ska(|_| Went::Heard), ska(|a| if a > 10 { Went::Skipped } else { Went::Heard }));
    assert!(refused < kept, "{kept} {refused}");
}

#[test]
fn a_genre_moved_by_hand_counts_at_once() {
    let ska = |lean: Option<f64>| {
        let mut w = world();
        w.moved = lean.map(|l| ("ska punk".to_owned(), l)).into_iter().collect();
        mean((0..20).map(|s| {
            share(&artists(&w, &play(&w, Controls::default(), 20, s, |_| Went::Heard)), |a| (11..=20).contains(&a))
        }))
    };
    assert!(ska(Some(-0.9)) < ska(None) && ska(None) < ska(Some(0.7)));
}

#[test]
fn the_control_sets_how_much_is_known() {
    let w = world();
    let known = |fresh: u8| {
        let c = Controls { fresh, ..Controls::default() };
        mean((0..20).map(|s| share(&artists(&w, &play(&w, c, 24, s, |_| Went::Heard)), |a| a % 2 == 1 || a == 0)))
    };
    let (little, usual, much) = (known(95), known(Controls::default().fresh), known(0));
    assert!(little < usual && usual < much, "{little} {usual} {much}");
    assert!((0.5..0.9).contains(&usual), "mostly known: {usual}");
}

#[test]
fn a_song_without_weight_never_plays() {
    let mut w = world();
    for s in w.songs.iter_mut().filter(|s| s.artist == 2) {
        s.weight = 0.0;
    }
    assert!((0..20).all(|s| !artists(&w, &play(&w, Controls::default(), 30, s, |_| Went::Heard)).contains(&2)));
}

#[test]
fn hints_that_meet_say_nothing_and_a_wide_genre_little() {
    let of = |genres: &[&str], hints: &[&str]| Around {
        genres: genres.iter().map(|g| (*g).to_owned()).collect(),
        hints: hints.iter().map(|g| (*g).to_owned()).collect(),
        ..Around::default()
    };
    let is = |a: &Around, b: &Around, n: f64| assert!((fits(a, b) - n).abs() < 1e-9, "{} {n}", fits(a, b));
    is(&of(&["dark wave"], &["punk"]), &of(&["hard rock"], &["punk"]), 0.0);
    is(&of(&["dark wave"], &["punk"]), &of(&["punk rock"], &[]), 0.75);
    is(&of(&["indie rock"], &[]), &of(&["indie pop"], &[]), 0.8);
    is(&of(&["ska punk"], &[]), &of(&["punk rock"], &[]), 1.3);
    is(&of(&["art rock"], &[]), &of(&["art rock"], &[]), 1.0);
    is(&of(&[], &[]), &of(&["art rock"], &[]), 0.75);
}

#[test]
fn it_ends_when_nothing_near_is_left_and_says_why_each_song_is_there() {
    let mut w = world();
    w.songs.truncate(SONGS_EACH * 3);
    let first = [Step { song: 0, back: false, went: Went::Heard }];
    let all = plan(&w, Controls::default(), &first, &[], 100, 1);
    assert!(all.len() < 18 && !all.is_empty());
    for p in &all {
        match &p.why {
            Reason::Back { to } => assert_eq!(to, "artist 0"),
            Reason::Near { from, .. } => assert!(from.starts_with("artist")),
        }
    }
    assert_eq!(plan(&World::default(), Controls::default(), &[], &[], 5, 1), []);
}

#[test]
fn how_a_song_went_is_read_from_how_far_it_was_heard() {
    let of = |ended, heard| Went::of(ended, heard, Some(200_000));
    assert_eq!(of(EndReason::Completed, 10), Went::Heard);
    assert_eq!(of(EndReason::Skipped, 190_000), Went::Heard);
    assert_eq!(of(EndReason::Skipped, 100_000), Went::Left);
    assert_eq!(of(EndReason::Skipped, 5_000), Went::Skipped);
    assert_eq!(of(EndReason::Stopped, 5_000), Went::Open);
    assert_eq!(Went::of(EndReason::Skipped, 90_000, None), Went::Left);
}

#[test]
fn a_lean_fades_and_one_evening_is_a_few_songs() {
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "{a} {b}");
    near(lean([(0, Went::Skipped)]), -0.6);
    near(lean([(45, Went::Skipped)]), -0.3);
    near(lean((0..10).map(|_| (0, Went::Skipped))), -1.2);
    near(lean([(0, Went::Heard), (0, Went::Skipped)]), -0.1);
    near(lean((0..30).map(|d| (d, Went::Skipped))), -2.0);
    near(lean((0..30).map(|d| (d, Went::Heard))), 2.0);
    near(lean([(0, Went::Open)]), 0.0);
}

#[test]
fn a_song_is_known_by_its_plays_and_its_artists() {
    assert_eq!(known(9, Some(3), 9), Known::Often);
    assert_eq!(known(9, Some(400), 9), Known::Once);
    assert_eq!(known(2, Some(400), 2), Known::Little);
    assert_eq!(known(0, None, 40), Known::Artist);
    assert_eq!(known(0, None, 3), Known::New);
}

/// Moving a song in the queue is a small hint of it, and no play.
#[test]
fn a_moved_song_is_neither_heard_nor_skipped() {
    let w = world();
    let step = |artist: usize, went| Step { song: artist * SONGS_EACH, back: false, went };
    let moved: Vec<Step> =
        (1..6).map(|a| step(a, Went::Raised)).chain((11..15).map(|a| step(a, Went::Lowered))).collect();
    assert!(genres(&w, &moved).is_empty());
    assert!(Went::Raised.says() > 0.0 && Went::Raised.says() < Went::Heard.says());
    assert!(Went::Lowered.says() < 0.0 && Went::Lowered.says() > Went::Left.says());
}
