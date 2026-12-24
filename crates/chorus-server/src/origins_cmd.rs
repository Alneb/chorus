//! `chorusd play-origins`: how the plays of each origin went, and of a radio's songs by what they were (SCROBBLES.md
//! §Where a play came from). Read-only, and it names no song and no artist.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use anyhow::Context as _;
use chorus_domain::play_origin::{PlayOrigin, PlayTally};
use chorus_domain::time::UnixMs;
use chorus_store::{OriginPlay, Store};

const DAY_MS: i64 = 86_400_000;

#[derive(Debug, clap::Args)]
pub struct PlayOriginsArgs {
    /// Only this user's plays.
    #[arg(long)]
    pub user: Option<String>,
    /// The plays of the last so many days.
    #[arg(long, default_value_t = 90)]
    pub days: u16,
}

/// A user's name, then what is counted: its place in the table, and its words.
type Rows = BTreeMap<(String, usize, String), PlayTally>;

pub async fn run(store: &Store, args: &PlayOriginsArgs) -> anyhow::Result<()> {
    let user = match &args.user {
        Some(name) => Some(store.user_by_name(name).await?.with_context(|| format!("no user named {name}"))?.id),
        None => None,
    };
    let since = UnixMs(chorus_services::scrobble::now().0 - i64::from(args.days) * DAY_MS);
    let plays = store.play_origins(user, since).await?;
    println!("{} plays of the last {} days", plays.len(), args.days);
    print!("{}", table(&count(&plays)));
    println!(
        "judged: ended, and not only stopped with the app; heard: to 80 % or more; early: left before 35 %; ±: how far\n\
         off a share may be with so few plays. Two shares differ when their ± don't meet."
    );
    Ok(())
}

fn count(plays: &[OriginPlay]) -> Rows {
    let mut rows = Rows::new();
    for p in plays {
        for (place, what) in rows_of(p.origin) {
            rows.entry((p.user.clone(), place, what)).or_default().add(p.went);
        }
    }
    rows
}

/// The rows a play counts in: its origin's, and a radio's song in those of the radio too.
fn rows_of(origin: Option<PlayOrigin>) -> Vec<(usize, String)> {
    let row = |at, what: &str| (at, what.to_owned());
    match origin {
        Some(PlayOrigin::Hand) => vec![row(0, "by hand")],
        Some(PlayOrigin::List) => vec![row(1, "list")],
        Some(PlayOrigin::Shuffle) => vec![row(2, "shuffle")],
        Some(PlayOrigin::Suggestion) => vec![row(3, "suggestion")],
        None => vec![row(4, "not known")],
        Some(PlayOrigin::Radio(spot)) => {
            let known = if spot.known.is_heard() { row(6, "radio, known song") } else { row(7, "radio, new song") };
            // By the first number: "6-10" comes before "11-20".
            let nth = |s: &str| s.split(['-', ' ']).next().and_then(|n| n.parse().ok()).unwrap_or(0_usize);
            let (stretch, freedom) = (spot.stretch(), spot.freedom());
            vec![
                row(5, "radio"),
                known,
                (100 + nth(stretch), format!("radio, song {stretch}")),
                (200 + nth(freedom), format!("radio, wander {freedom}")),
            ]
        }
    }
}

fn table(rows: &Rows) -> String {
    let mut out =
        format!("{:<16} {:<22} {:>6} {:>7} {:>14} {:>14}\n", "user", "came from", "plays", "judged", "heard", "early");
    for ((user, _, what), t) in rows {
        let share = |part| t.share(part).map_or_else(|| "-".to_owned(), |(p, off)| format!("{p:.0} % ± {off:.0}"));
        let _ = writeln!(
            out,
            "{user:<16} {what:<22} {:>6} {:>7} {:>14} {:>14}",
            t.plays,
            t.judged,
            share(t.heard),
            share(t.early)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use chorus_domain::play_origin::RadioSpot;
    use chorus_domain::radio::{Known, Went};

    use super::*;

    #[test]
    fn a_radio_song_counts_by_what_it_was_and_the_rows_keep_their_order() {
        let of = |origin, went| OriginPlay { user: "ann".into(), origin, went };
        let radio = |place, wander, known| Some(PlayOrigin::Radio(RadioSpot { known, place, wander }));
        let plays = [
            of(radio(12, 80, Known::New), Went::Skipped),
            of(radio(7, 10, Known::Often), Went::Heard),
            of(Some(PlayOrigin::Hand), Went::Heard),
            of(None, Went::Open),
        ];
        let rows = count(&plays);
        let got: Vec<(&str, u32, u32)> = rows.iter().map(|((_, _, w), t)| (w.as_str(), t.plays, t.early)).collect();
        assert_eq!(
            got,
            [
                ("by hand", 1, 0),
                ("not known", 1, 0),
                ("radio", 2, 1),
                ("radio, known song", 1, 0),
                ("radio, new song", 1, 1),
                ("radio, song 6-10", 1, 0),
                ("radio, song 11-20", 1, 1),
                ("radio, wander 0-24", 1, 0),
                ("radio, wander 75-100", 1, 1),
            ]
        );
        let text = table(&rows);
        assert_eq!(text.lines().count(), 10);
        assert!(text.lines().nth(2).is_some_and(|l| l.ends_with('-')), "nothing to judge:\n{text}");
    }
}
