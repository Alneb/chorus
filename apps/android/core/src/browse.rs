//! The library's lists: what each can be sorted by, and the letter each row stands under. The sorting
//! itself is client-core's, shared with the terminal and the web.

use chorus_client_core::sorting::{self, Choice, Keys, Order};

use crate::app::Chorus;

/// A list of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Browsed {
    Albums,
    Artists,
    Playlists,
    Songs,
    /// An artist's albums, here and elsewhere.
    Discography,
}

/// How a list is sorted: [`SortWay::by`], and whether it is turned round.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct Sorting {
    pub by: String,
    pub reversed: bool,
}

/// One order a list has.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SortWay {
    /// For [`Sorting::by`], and to remember it by.
    pub by: String,
    pub says: String,
    /// "A–Z", "newest first".
    pub usual: String,
    /// The same turned round.
    pub turned: String,
}

impl Browsed {
    /// Its orders, the usual one first.
    const fn orders(self) -> &'static [(Order, &'static str)] {
        match self {
            Self::Albums => &[
                (Order::Added, "Date added"),
                (Order::Title, "Title"),
                (Order::Artist, "Artist"),
                (Order::Year, "Year"),
                (Order::Songs, "Number of songs"),
            ],
            Self::Artists => &[(Order::Artist, "Name"), (Order::Songs, "Number of albums")],
            Self::Playlists => &[
                (Order::Title, "Name"),
                (Order::Added, "Last song added"),
                (Order::Made, "Date made"),
                (Order::Songs, "Number of songs"),
            ],
            Self::Discography => &[
                (Order::Year, "Year"),
                (Order::Title, "Title"),
                (Order::Added, "Date added"),
                (Order::Songs, "Number of songs"),
            ],
            Self::Songs => &[
                (Order::Title, "Title"),
                (Order::Artist, "Artist"),
                (Order::Album, "Album"),
                (Order::Added, "Date added"),
                (Order::Year, "Year"),
                (Order::Length, "Length"),
                (Order::Rating, "Your rating"),
            ],
        }
    }

    /// The order asked for; the usual one when this list has no such order (any more).
    fn choice(self, how: &Sorting) -> Choice {
        let found = self.orders().iter().find(|(order, _)| name(*order) == how.by);
        found.map_or(Choice { by: self.orders()[0].0, reversed: false }, |(by, _)| Choice {
            by: *by,
            reversed: how.reversed,
        })
    }

    /// `rows` in the order asked for, each drawn by `draw` with the letter it stands under.
    pub fn sorted<T, R>(
        self,
        how: &Sorting,
        rows: &[T],
        keys: impl Fn(&T) -> Keys,
        draw: impl Fn(&T, String) -> R,
    ) -> Vec<R> {
        let (keys, choice) = (rows.iter().map(keys).collect::<Vec<_>>(), self.choice(how));
        let letter = |i: usize| sorting::letter(&keys[i], choice.by).unwrap_or_default();
        sorting::order(&keys, choice).into_iter().map(|i| draw(&rows[i], letter(i))).collect()
    }
}

/// What an order is remembered by.
pub fn name(order: Order) -> String {
    format!("{order:?}").to_lowercase()
}

#[uniffi::export]
impl Chorus {
    /// The orders of a list, the usual one first.
    pub fn sort_ways(&self, list: Browsed) -> Vec<SortWay> {
        let way = |(order, says): &(Order, &str)| SortWay {
            by: name(*order),
            says: (*says).to_owned(),
            usual: order.direction(false).to_owned(),
            turned: order.direction(true).to_owned(),
        };
        list.orders().iter().map(way).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_keeps_to_the_orders_it_has() {
        let by = |by: &str, reversed| Browsed::Artists.choice(&Sorting { by: by.into(), reversed });
        assert_eq!(by("songs", true), Choice { by: Order::Songs, reversed: true });
        assert_eq!(by("year", true), Choice { by: Order::Artist, reversed: false }, "artists have no year");
        assert_eq!(by("", false).by, Order::Artist);
    }

    #[test]
    fn rows_stand_under_their_letter_only_where_letters_sort_them() {
        let rows = ["The Cure", "Édith", "808 State"];
        let keys = |s: &&str| Keys { artist: Some((*s).into()), songs: Some(1), ..Keys::default() };
        let of = |by: &str| {
            let how = Sorting { by: by.into(), reversed: false };
            Browsed::Artists.sorted(&how, &rows, keys, |s, letter| format!("{letter} {s}"))
        };
        assert_eq!(of("artist"), ["# 808 State", "C The Cure", "E Édith"]);
        assert_eq!(of("songs"), [" The Cure", " Édith", " 808 State"]);
    }
}
