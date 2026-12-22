//! The rules the browser has its own copy of (web/src/lib/view.ts) [G-339]: both are held to
//! `tests/view-examples.json`, so neither can drift alone.

use std::collections::BTreeMap;

use chorus_client_core::format::clock;
use chorus_client_core::lyrics::{current_line, line_start};
use chorus_client_core::sorting::{Choice, Keys, ListKind, Order, order};
use chorus_domain::lyrics::parse;
use chorus_domain::time::Position;
use serde::Deserialize;

#[derive(Deserialize)]
struct Examples {
    orders: BTreeMap<ListKind, Vec<(Order, String)>>,
    lines: Vec<Said>,
    choose: Vec<Chosen>,
    sorts: Vec<Sorted>,
    lyrics: Sung,
    clocks: Vec<(u64, String)>,
}

#[derive(Deserialize)]
struct Said {
    list: ListKind,
    #[serde(flatten)]
    choice: Choice,
    line: Option<String>,
}

#[derive(Deserialize)]
struct Chosen {
    from: Choice,
    by: Order,
    to: Choice,
}

#[derive(Deserialize)]
struct Sorted {
    why: String,
    #[serde(flatten)]
    choice: Choice,
    rows: Vec<Keys>,
    order: Vec<usize>,
}

#[derive(Deserialize)]
struct Sung {
    starts: Vec<u64>,
    at: Vec<At>,
    seeks: Vec<Seek>,
}

#[derive(Deserialize)]
struct At {
    offset: i64,
    position: u64,
    line: Option<usize>,
}

#[derive(Deserialize)]
struct Seek {
    offset: i64,
    line: usize,
    to: u64,
}

fn examples() -> Examples {
    serde_json::from_str(include_str!("../view-examples.json")).unwrap()
}

#[test]
fn every_lists_orders_and_their_names() {
    let orders = examples().orders;
    assert_eq!(orders.len(), 11, "a list without an example");
    for (list, expected) in orders {
        let ours: Vec<_> = list.orders().iter().map(|o| (*o, list.label(*o).to_owned())).collect();
        assert_eq!(ours, expected, "{list:?}");
    }
}

#[test]
fn choices_are_said_turned_and_sorted_by_the_examples() {
    let e = examples();
    for Said { list, choice, line } in e.lines {
        assert_eq!(choice.line(list), line, "{list:?} {choice:?}");
    }
    for Chosen { from, by, to } in e.choose {
        assert_eq!(from.choose(by), to);
    }
    for s in e.sorts {
        assert_eq!(order(&s.rows, s.choice), s.order, "{}", s.why);
    }
}

#[test]
fn lyric_lines_and_clocks_follow_the_examples() {
    let Examples { lyrics: Sung { starts, at, seeks }, clocks, .. } = examples();
    let text: Vec<_> = starts.iter().map(|ms| format!("[00:{:02}.00] line", ms / 1000)).collect();
    let words = parse(&text.join("\n")).lyrics.unwrap();
    for At { offset, position, line } in at {
        assert_eq!(current_line(&words, offset, Position(position)), line, "at {position}, offset {offset}");
    }
    for Seek { offset, line, to } in seeks {
        assert_eq!(line_start(&words, offset, line), Some(Position(to)), "line {line}, offset {offset}");
    }
    for (ms, text) in clocks {
        assert_eq!(clock(ms), text);
    }
}
