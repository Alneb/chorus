//! Who took part in the library's albums, as a file of a source says.

use chorus_domain::catalog::CreditRole;

/// What one person or group did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The source's number of them; 0 where it has none.
    pub id: u64,
    pub name: String,
    /// As the cover prints the name, where that is another.
    pub credited_as: Option<String>,
    pub role: CreditRole,
    /// What the role leaves out, in the source's words: "electric guitar".
    pub what: Option<String>,
}

/// An album of the library to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub id: i64,
    pub artist: String,
    pub title: String,
    pub barcode: Option<String>,
    /// Its songs by their own number.
    pub songs: Vec<(i64, String)>,
}

/// What an edition of the source says of an album of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub album: i64,
    /// The source's number of the edition.
    pub edition: u64,
    /// Said of the whole album.
    pub people: Vec<Person>,
    /// Said of a song, by our number of it.
    pub songs: Vec<(i64, Vec<Person>)>,
}
