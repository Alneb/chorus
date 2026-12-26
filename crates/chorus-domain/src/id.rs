//! Typed identifiers.
//!
//! * [`Id<T>`]: chorus's own row id, an `i64` tagged with the entity it names. `Id<Recording>`
//!   and `Id<Release>` are different types, so they cannot be swapped by accident, and the tag
//!   costs nothing at runtime (`PhantomData<fn() -> T>` keeps it `Copy` and `Send` regardless of
//!   `T`).
//! * [`Uid<T>`]: the **public** id of the same entity, its UUIDv7 `uuid` column. It is what the
//!   API, Subsonic apps and client caches see: it survives database rebuilds, a merged-away one
//!   still resolves (through `redirect`), and a client can mint one offline. A different type
//!   from `Id<T>`, so a row id can't leak onto the wire or a uuid into SQL by accident.
//! * [`Mbid<T>`]: a MusicBrainz identifier (a UUID) tagged the same way. An artist MBID passed
//!   where a recording MBID belongs fails to compile; MusicBrainz lookups by the wrong kind of id
//!   silently return "not found", so this class of bug would otherwise be invisible.
//! * [`Isrc`], [`Upc`]: validated industry codes, the bridge between providers (Deezer, Spotify
//!   exports, MusicBrainz) when no MBID is known.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// chorus's own identifier for an entity of kind `T`.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id<T> {
    raw: i64,
    #[serde(skip)]
    kind: PhantomData<fn() -> T>,
}

impl<T> Id<T> {
    /// Wrap a raw row id. Only the store should call this, when reading rows.
    pub const fn from_raw(raw: i64) -> Self {
        Self { raw, kind: PhantomData }
    }

    /// The raw value, for binding into SQL.
    pub const fn raw(self) -> i64 {
        self.raw
    }
}

// Manual impls: deriving would demand `T: Clone`/`T: PartialEq`…, which the uninhabited marker
// types cannot (and need not) provide.
impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Id<T> {}
impl<T> PartialEq for Id<T> {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}
impl<T> Eq for Id<T> {}
impl<T> PartialOrd for Id<T> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl<T> Ord for Id<T> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.raw.cmp(&other.raw)
    }
}
impl<T> Hash for Id<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.raw.hash(state);
    }
}
impl<T> fmt::Debug for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The type name makes logs self-describing: `Id<Recording>(42)`.
        let full = std::any::type_name::<T>();
        let short = full.rsplit("::").next().unwrap_or(full);
        write!(f, "Id<{short}>({})", self.raw)
    }
}

/// Per-kind aliases. **Wire types use these**, not `Id<…>` spelled out: the OpenAPI derive sees
/// a plain named type and emits a `$ref` to the named schema (`TrackId`), which the generated
/// clients brand. Spelling `Id<Track>` in a type deriving `ToSchema` fails to compile (the marker
/// has no schema), so the rule can't be forgotten.
pub type ArtistId = Id<crate::entity::Artist>;
pub type ReleaseGroupId = Id<crate::entity::ReleaseGroup>;
pub type ReleaseId = Id<crate::entity::Release>;
pub type RecordingId = Id<crate::entity::Recording>;
pub type TrackId = Id<crate::entity::Track>;
pub type CopyId = Id<crate::entity::Copy>;
pub type UserId = Id<crate::entity::User>;
pub type LibraryId = Id<crate::entity::Library>;
/// A library directory's row id (`library_dir.id`).
pub type LibraryDirId = Id<crate::entity::LibraryDir>;
pub type DeviceId = Id<crate::entity::Device>;
pub type PlaylistId = Id<crate::entity::Playlist>;
pub type PlaylistFolderId = Id<crate::entity::PlaylistFolder>;
pub type PlaylistEntryId = Id<crate::entity::PlaylistEntry>;
pub type ListenId = Id<crate::entity::Listen>;
pub type ScrobbleAccountId = Id<crate::entity::ScrobbleAccount>;
pub type ImportJobId = Id<crate::entity::ImportJob>;
pub type PlayEventId = Id<crate::entity::PlayEvent>;
pub type RequestId = Id<crate::entity::Request>;
pub type JobId = Id<crate::entity::Job>;

/// The public id of an entity of kind `T` (see the module docs). Serialises as the lowercase
/// hyphenated uuid.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Uid<T> {
    uuid: Uuid,
    #[serde(skip)]
    kind: PhantomData<fn() -> T>,
}

impl<T> Uid<T> {
    /// Wrap a uuid read from a row or a request.
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self { uuid, kind: PhantomData }
    }

    /// A fixed id from a number, for tests and fixtures (`00000000-…-000000000007`). Real ids
    /// are minted (`Uuid::now_v7`), save [`Self::derived`]'s.
    pub const fn from_u128(n: u128) -> Self {
        Self::from_uuid(Uuid::from_u128(n))
    }

    /// The id that `words` have as a `kind`, on whatever device it is worked out: for what gets its row only later
    /// (`chorus_wire::own_songs`). A UUIDv8, so it is none that was minted.
    pub fn derived(kind: &str, words: &str) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(kind.as_bytes()).update(&[0]).update(words.as_bytes());
        let mut bytes = [0; 16];
        h.finalize_xof().fill(&mut bytes);
        Self::from_uuid(uuid::Builder::from_custom_bytes(bytes).into_uuid())
    }

    /// Parse any spelling `Uuid` accepts; the nil uuid is refused (never issued).
    pub fn parse(s: &str) -> Result<Self, IdError> {
        let uuid = Uuid::parse_str(s.trim()).map_err(|_| IdError::NotUuid(s.to_owned()))?;
        if uuid.is_nil() {
            return Err(IdError::NilUuid);
        }
        Ok(Self::from_uuid(uuid))
    }

    pub const fn uuid(self) -> Uuid {
        self.uuid
    }

    /// The same uuid seen as another kind. Only for code that has *checked* the kind elsewhere
    /// (a redirect row names its entity); the name makes every use easy to find.
    pub const fn cast<U>(self) -> Uid<U> {
        Uid::from_uuid(self.uuid)
    }
}

impl<T> Clone for Uid<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Uid<T> {}
impl<T> PartialEq for Uid<T> {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
    }
}
impl<T> Eq for Uid<T> {}
impl<T> PartialOrd for Uid<T> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl<T> Ord for Uid<T> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.uuid.cmp(&other.uuid)
    }
}
impl<T> Hash for Uid<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.uuid.hash(state);
    }
}
impl<T> fmt::Debug for Uid<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let full = std::any::type_name::<T>();
        let short = full.rsplit("::").next().unwrap_or(full);
        write!(f, "Uid<{short}>({})", self.uuid)
    }
}
impl<T> fmt::Display for Uid<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.uuid.hyphenated())
    }
}
impl<T> std::str::FromStr for Uid<T> {
    type Err = IdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Public-id aliases, for wire types (named schemas, like the `Id` aliases above).
pub type ArtistUid = Uid<crate::entity::Artist>;
pub type ReleaseGroupUid = Uid<crate::entity::ReleaseGroup>;
pub type ReleaseUid = Uid<crate::entity::Release>;
pub type RecordingUid = Uid<crate::entity::Recording>;
pub type TrackUid = Uid<crate::entity::Track>;
pub type CopyUid = Uid<crate::entity::Copy>;
pub type PlaylistUid = Uid<crate::entity::Playlist>;
pub type PlaylistFolderUid = Uid<crate::entity::PlaylistFolder>;
pub type PlaylistEntryUid = Uid<crate::entity::PlaylistEntry>;
pub type EventUid = Uid<crate::entity::Event>;
pub type ReviewUid = Uid<crate::entity::Review>;
pub type UserUid = Uid<crate::entity::User>;
pub type DeviceUid = Uid<crate::entity::Device>;
pub type ListenUid = Uid<crate::entity::Listen>;
pub type ScrobbleAccountUid = Uid<crate::entity::ScrobbleAccount>;
pub type ImportJobUid = Uid<crate::entity::ImportJob>;
pub type CopyRuleUid = Uid<crate::entity::CopyRule>;
pub type LibraryUid = Uid<crate::entity::Library>;
pub type LibraryDirUid = Uid<crate::entity::LibraryDir>;
pub type GenreUid = Uid<crate::entity::Genre>;

/// A MusicBrainz identifier for an entity of kind `T`.
#[derive(Serialize)]
#[serde(transparent)]
pub struct Mbid<T> {
    uuid: Uuid,
    #[serde(skip)]
    kind: PhantomData<fn() -> T>,
}

/// Why a string is not a valid identifier or code.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum IdError {
    #[error("not a UUID: {0:?}")]
    NotUuid(String),
    #[error("the nil UUID is not a MusicBrainz id")]
    NilUuid,
    #[error("not an ISRC (CC-XXX-YY-NNNNN): {0:?}")]
    BadIsrc(String),
    #[error("not a UPC/EAN (12 or 13 digits with a valid check digit): {0:?}")]
    BadUpc(String),
}

impl<T> Mbid<T> {
    /// Parse an MBID. Accepts any case and hyphenation `Uuid` accepts; refuses the nil UUID,
    /// which some taggers write as a "no id" placeholder.
    pub fn parse(s: &str) -> Result<Self, IdError> {
        let uuid = Uuid::parse_str(s.trim()).map_err(|_| IdError::NotUuid(s.to_owned()))?;
        if uuid.is_nil() {
            return Err(IdError::NilUuid);
        }
        Ok(Self { uuid, kind: PhantomData })
    }

    pub const fn uuid(self) -> Uuid {
        self.uuid
    }
}

/// As [`Mbid::parse`]: what a client sends is held to the same rule as what is read back.
impl<'de, T> Deserialize<'de> for Mbid<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

impl<T> Clone for Mbid<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Mbid<T> {}
impl<T> PartialEq for Mbid<T> {
    fn eq(&self, other: &Self) -> bool {
        self.uuid == other.uuid
    }
}
impl<T> Eq for Mbid<T> {}
impl<T> Hash for Mbid<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.uuid.hash(state);
    }
}
impl<T> fmt::Debug for Mbid<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let full = std::any::type_name::<T>();
        let short = full.rsplit("::").next().unwrap_or(full);
        write!(f, "Mbid<{short}>({})", self.uuid)
    }
}
impl<T> fmt::Display for Mbid<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // MusicBrainz's canonical form: lowercase, hyphenated.
        write!(f, "{}", self.uuid.hyphenated())
    }
}

/// An International Standard Recording Code, normalised to 12 uppercase characters without
/// hyphens (`USRC17607839`). Layout: country (2 letters), registrant (3 alphanumerics),
/// year (2 digits), designation (5 digits).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Isrc(String);

impl Isrc {
    pub fn parse(s: &str) -> Result<Self, IdError> {
        let norm: String =
            s.chars().filter(|c| *c != '-' && !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
        let b = norm.as_bytes();
        let ok = b.len() == 12
            && b[..2].iter().all(u8::is_ascii_uppercase)
            && b[2..5].iter().all(u8::is_ascii_alphanumeric)
            && b[5..].iter().all(u8::is_ascii_digit);
        if ok { Ok(Self(norm)) } else { Err(IdError::BadIsrc(s.to_owned())) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Isrc {
    type Error = IdError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s)
    }
}
impl From<Isrc> for String {
    fn from(i: Isrc) -> Self {
        i.0
    }
}

/// A release barcode: UPC-A (12 digits) or EAN-13 (13 digits), check digit verified. Stored as
/// the 13-digit EAN form (a UPC-A is an EAN-13 with a leading zero) so both spellings of one
/// barcode compare equal.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Upc(String);

impl Upc {
    pub fn parse(s: &str) -> Result<Self, IdError> {
        let digits: String = s.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
        let ean = match digits.len() {
            12 => format!("0{digits}"),
            13 => digits,
            _ => return Err(IdError::BadUpc(s.to_owned())),
        };
        if !ean.bytes().all(|b| b.is_ascii_digit()) {
            return Err(IdError::BadUpc(s.to_owned()));
        }
        // EAN-13 check: weights 1,3,1,3… over the first 12 digits.
        let d: Vec<u32> = ean.bytes().map(|b| u32::from(b - b'0')).collect();
        let sum: u32 = d[..12].iter().enumerate().map(|(i, v)| if i % 2 == 0 { *v } else { v * 3 }).sum();
        let check = (10 - sum % 10) % 10;
        if check == d[12] { Ok(Self(ean)) } else { Err(IdError::BadUpc(s.to_owned())) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Upc {
    type Error = IdError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::parse(&s)
    }
}
impl From<Upc> for String {
    fn from(u: Upc) -> Self {
        u.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{Artist, Recording};

    #[test]
    fn ids_of_different_kinds_are_different_types() {
        let r: Id<Recording> = Id::from_raw(7);
        assert_eq!(r.raw(), 7);
        assert_eq!(format!("{r:?}"), "Id<Recording>(7)");
        // `let a: Id<Artist> = r;` does not compile, which is the point; checked by the
        // compile-fail doc test on `Id` would need trybuild, so the type annotation here stands in.
        let a: Id<Artist> = Id::from_raw(7);
        assert_eq!(a.raw(), r.raw());
    }

    #[test]
    fn uids_print_canonically_and_refuse_nil() {
        let u: Uid<Recording> = Uid::parse("0190F3A4-7B2C-7D3E-8F40-123456789ABC").unwrap();
        assert_eq!(u.to_string(), "0190f3a4-7b2c-7d3e-8f40-123456789abc");
        assert_eq!(serde_json::to_string(&u).unwrap(), "\"0190f3a4-7b2c-7d3e-8f40-123456789abc\"");
        assert_eq!(format!("{u:?}"), "Uid<Recording>(0190f3a4-7b2c-7d3e-8f40-123456789abc)");
        assert_eq!(Uid::<Recording>::parse("00000000-0000-0000-0000-000000000000"), Err(IdError::NilUuid));
    }

    #[test]
    fn mbid_parses_and_refuses_nil() {
        let m: Mbid<Recording> = Mbid::parse("B1A9C0E9-D987-4042-AE91-78D6A3267D69").unwrap();
        assert_eq!(m.to_string(), "b1a9c0e9-d987-4042-ae91-78d6a3267d69");
        assert_eq!(Mbid::<Recording>::parse("00000000-0000-0000-0000-000000000000"), Err(IdError::NilUuid));
        assert!(Mbid::<Recording>::parse("not-a-uuid").is_err());
        assert!(serde_json::from_str::<Mbid<Recording>>("\"00000000-0000-0000-0000-000000000000\"").is_err());
    }

    #[test]
    fn isrc_normalises_and_validates() {
        assert_eq!(Isrc::parse("us-rc1-76-07839").unwrap().as_str(), "USRC17607839");
        assert!(Isrc::parse("USRC1760783").is_err()); // 11 chars
        assert!(Isrc::parse("1SRC17607839").is_err()); // country must be letters
    }

    #[test]
    fn upc_and_ean_spellings_compare_equal() {
        // A real UPC-A (check digit 2) and its EAN-13 form.
        let upc = Upc::parse("036000291452").unwrap();
        let ean = Upc::parse("0036000291452").unwrap();
        assert_eq!(upc, ean);
        assert!(Upc::parse("036000291453").is_err()); // wrong check digit
    }
}
