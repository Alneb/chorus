//! What a person wants to have [G-035] (docs/design/DISCOVERY.md §Wanted): albums that aren't here, lack songs or are
//! here in lossy files alone, where to buy them, and the artists whose new albums come to the list by themselves.
//!
//! Nothing marks an album as got: whether it is here is told from the library's files whenever the list is read,
//! however they came (bought, ripped, downloaded).

use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::{ArtistUid, Id, Mbid, ReleaseUid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_providers::fresh::FreshRelease;
use chorus_store::{AlbumFiles, NewWanted, StoreError, WantedRow};

use crate::discover::cover::Picture;
use crate::error::{Result, ServiceError};
use crate::metadata::albums::album_key;
use crate::releases::NOT_NEW;
use crate::services::{area, write};
use crate::whole::{AlbumAt, ArtistAt, Whole};

/// Kinds that come from an artist one follows: a single is on the album soon.
const FOLLOWED: [&str; 2] = ["album", "ep"];
const LONGEST_NAME: usize = 300;

/// A shop's page for an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shop {
    pub name: &'static str,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedAlbum {
    pub id: i64,
    /// Its page.
    pub at: String,
    pub title: String,
    pub artist: String,
    pub date: Option<String>,
    pub picture: Option<Picture>,
    /// It in the library.
    pub ours: Option<ReleaseUid>,
    /// Wanted in better quality; else whole.
    pub better: bool,
    /// It came from an artist they follow.
    pub followed: bool,
    /// Its songs with a file here, and how many there are where that is known.
    pub have: u32,
    pub songs: Option<u32>,
    /// It is here as it was wanted.
    pub got: bool,
    pub shops: Vec<Shop>,
    pub added: UnixMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedArtist {
    pub id: i64,
    pub name: String,
    /// Their page; `None`: found by their name.
    pub at: Option<String>,
    pub here: Option<ArtistUid>,
}

area!(
    /// What a person wants to have.
    Wanted,
    wanted
);

/// `text` for a query or a part of a path.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.extend([b >> 4, b & 15].map(|d| char::from(b"0123456789ABCDEF"[usize::from(d)])));
        }
    }
    out
}

/// Where the album may be bought: its Bandcamp page where that is known, else what the shops find.
fn shops(at: &str, artist: &str, title: &str) -> Vec<Shop> {
    let bandcamp = at.strip_prefix("bandcamp:").filter(|page| page.starts_with("https://")).map(str::to_owned);
    let words = escaped(&format!("{artist} {title}").replace('/', " "));
    vec![
        Shop {
            name: "Bandcamp",
            url: bandcamp.unwrap_or_else(|| format!("https://bandcamp.com/search?q={words}&item_type=a")),
        },
        Shop { name: "Qobuz", url: format!("https://www.qobuz.com/us-en/search/albums/{words}") },
        Shop { name: "Discogs", url: format!("https://www.discogs.com/search/?q={words}&type=release") },
    ]
}

/// How many of its songs are known to be missing: by the numbers here, or by how many it should have.
fn missing(files: AlbumFiles, songs: Option<u32>) -> u32 {
    files.missing.max(songs.unwrap_or(0).saturating_sub(files.have))
}

fn same_album(a: (&str, &str), b: (&str, &str)) -> bool {
    NameKey::artist(a.0) == NameKey::artist(b.0) && album_key(a.1) == album_key(b.1)
}

impl Wanted<'_> {
    /// The album here of that name by the artist.
    pub(crate) async fn ours(&self, artist: &str, title: &str) -> Result<Option<ReleaseUid>, StoreError> {
        match self.here("", artist, title).await? {
            Some(id) => self.store.uid_of(id).await,
            None => Ok(None),
        }
    }

    /// The release here that a row means: the one its address names, else one of that name by the artist.
    async fn here(&self, at: &str, artist: &str, title: &str) -> Result<Option<Id<Release>>, StoreError> {
        let at: Option<AlbumAt> = at.parse().ok();
        if let Some(AlbumAt::Ours(uid)) = &at
            && let Some(id) = self.store.resolve_uid(*uid).await?.id()
        {
            return Ok(Some(id));
        }
        let title = album_key(title);
        let first = artist.split_once(", ").map(|(first, _)| first);
        for name in std::iter::once(artist).chain(first) {
            let named = self.store.releases_of_name(&NameKey::artist(name)).await?;
            let mut found: Vec<Id<Release>> =
                named.into_iter().filter(|r| !r.hidden && album_key(&r.title) == title).map(|r| r.id).collect();
            if let Some(AlbumAt::Record(r)) = &at
                && r.source == Source::MusicBrainz
            {
                // An artist may have two albums of one name.
                let known = self.store.album_mbids(&found).await?;
                found.retain(|id| known.get(id).is_none_or(|mbid| mbid == r.external_id()));
            }
            if let Some(id) = found.first() {
                return Ok(Some(*id));
            }
        }
        Ok(None)
    }

    /// The user's list, the last one added first.
    pub async fn albums(&self, user: UserId) -> Result<Vec<WantedAlbum>> {
        let rows = self.store.wanted_albums(user).await?;
        let mut here = Vec::with_capacity(rows.len());
        for WantedRow { album, .. } in &rows {
            here.push(self.here(&album.at, &album.artist, &album.title).await?);
        }
        let ids: Vec<Id<Release>> = here.iter().flatten().copied().collect();
        let files = self.store.files_of_albums(&ids).await?;
        let uids = self.store.uids_of(&ids).await?;
        let row = |(WantedRow { id, album, added }, here): (WantedRow, Option<Id<Release>>)| {
            let files = here.and_then(|r| files.get(&r)).copied().unwrap_or_default();
            let lacks = missing(files, album.songs);
            WantedAlbum {
                id,
                shops: shops(&album.at, &album.artist, &album.title),
                at: album.at,
                title: album.title,
                artist: album.artist,
                date: album.date,
                picture: album.picture.and_then(|p| serde_json::from_str(&p).ok()),
                ours: here.and_then(|r| uids.get(&r)).copied(),
                better: album.better,
                followed: album.followed,
                have: files.have,
                songs: album.songs.or_else(|| (files.have > 0).then_some(files.have + lacks)),
                got: files.have > 0 && lacks == 0 && (files.lossless || !album.better),
                added,
            }
        };
        Ok(rows.into_iter().zip(here).map(row).collect())
    }

    /// Want an album, by its page's address: the whole of it, or in better quality when all of it is here.
    pub async fn want(&self, whole: &Whole<'_>, user: UserId, at: &AlbumAt, now: UnixMs) -> Result<WantedAlbum> {
        let found = whole.album(at, now).await?;
        let here = match found.ours {
            Some(uid) => self.store.resolve_uid(uid).await?.id(),
            None => None,
        };
        let files = match here {
            Some(id) => self.store.files_of_albums(&[id]).await?.remove(&id).unwrap_or_default(),
            None => AlbumFiles::default(),
        };
        let songs = found.complete.then(|| u32::try_from(found.tracks.len()).unwrap_or(u32::MAX));
        let better = files.have > 0 && missing(files, songs) == 0;
        if better && files.lossless {
            return Err(ServiceError::Conflict("All of it is here already, in lossless files.".into()));
        }
        let artists: Vec<String> = found.artists.into_iter().map(|(name, _)| name).collect();
        let album = NewWanted {
            at: found.ours.map_or(found.at, AlbumAt::Ours).to_string(),
            better,
            title: found.title,
            artist: artists.join(", "),
            date: found.date.map(|d| d.to_string()),
            songs,
            picture: found.thumbnail.and_then(|p| serde_json::to_string(&p).ok()),
            followed: false,
        };
        write(self.store, async |tx| tx.want_album(user, &album).await).await?;
        let all = self.albums(user).await?;
        all.into_iter().find(|w| w.at == album.at).ok_or(ServiceError::NotFound("album"))
    }

    pub async fn forget(&self, user: UserId, id: i64) -> Result<()> {
        let gone = write(self.store, async |tx| tx.unwant_album(user, id).await).await?;
        if gone { Ok(()) } else { Err(ServiceError::NotFound("album")) }
    }

    /// The artists whose new albums the user wants, by name.
    pub async fn artists(&self, user: UserId) -> Result<Vec<WantedArtist>> {
        let rows = self.store.wanted_artists(user).await?;
        let mut all = Vec::with_capacity(rows.len());
        for a in rows {
            let here = match (a.here, a.mbid) {
                (None, None) => self.store.artist_of_name(&NameKey::artist(&a.name)).await?,
                (here, _) => here,
            };
            let at = match (here, a.mbid) {
                (Some(uid), _) => Some(ArtistAt::Ours(uid)),
                (None, Some(mbid)) => {
                    RecordRef::new(Source::MusicBrainz, RecordKind::Artist, mbid.to_string()).ok().map(ArtistAt::Record)
                }
                (None, None) => None,
            };
            all.push(WantedArtist { id: a.id, name: a.name, at: at.map(|a| a.to_string()), here });
        }
        Ok(all)
    }

    /// Follow an artist: what they put out from now on comes to the list. `at`: their page, which may say who they
    /// are at MusicBrainz; else they are known by their name.
    pub async fn follow(&self, user: UserId, at: Option<&ArtistAt>, name: &str) -> Result<WantedArtist> {
        let name = name.trim();
        if name.is_empty() || name.len() > LONGEST_NAME {
            return Err(ServiceError::Refused("an artist needs a name".into()));
        }
        let mbid: Option<Mbid<Artist>> = match at {
            Some(ArtistAt::Ours(uid)) => {
                let id = self.store.resolve_uid(*uid).await?.id().ok_or(ServiceError::NotFound("artist"))?;
                self.store.artist_mbid(id).await?
            }
            Some(ArtistAt::Record(r)) if r.source == Source::MusicBrainz => Mbid::parse(r.external_id()).ok(),
            Some(ArtistAt::Record(_) | ArtistAt::Provider(_)) | None => None,
        };
        let key = NameKey::artist(name);
        let who = mbid.map_or_else(|| key.as_str().to_owned(), |m| m.to_string());
        write(self.store, async |tx| tx.want_artist(user, &who, name, mbid).await).await?;
        let all = self.artists(user).await?;
        all.into_iter().find(|a| a.name == name).ok_or(ServiceError::NotFound("artist"))
    }

    pub async fn unfollow(&self, user: UserId, id: i64) -> Result<()> {
        let gone = write(self.store, async |tx| tx.unwant_artist(user, id).await).await?;
        if gone { Ok(()) } else { Err(ServiceError::NotFound("artist")) }
    }

    /// Put the new albums of followed artists on the user's list, but those that are here. How many came.
    pub async fn new_albums(&self, user: UserId, fresh: &[FreshRelease]) -> Result<usize> {
        let artists = self.store.wanted_artists(user).await?;
        if artists.is_empty() {
            return Ok(0);
        }
        let is = |said: &Option<String>, kinds: &[&str]| {
            said.as_deref().is_some_and(|k| kinds.iter().any(|one| k.eq_ignore_ascii_case(one)))
        };
        let by_them = |r: &&FreshRelease| {
            artists.iter().any(|a| match a.mbid {
                Some(mbid) => r.artist_mbids.contains(&mbid.to_string()),
                None => NameKey::artist(&a.name) == NameKey::artist(&r.artist),
            })
        };
        let mut there: Vec<(String, String)> =
            self.store.wanted_albums(user).await?.into_iter().map(|w| (w.album.artist, w.album.title)).collect();
        let mut came = 0;
        for r in fresh.iter().filter(|r| is(&r.kind, &FOLLOWED) && !is(&r.second_kind, &NOT_NEW)).filter(by_them) {
            let Some(group) = r.release_group_mbid.as_deref() else { continue };
            let Ok(record) = RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, group) else { continue };
            let picture = Picture::of_record(&record).and_then(|p| serde_json::to_string(&p).ok());
            let at = AlbumAt::Record(record).to_string();
            if there.iter().any(|(artist, title)| same_album((artist, title), (&r.artist, &r.title)))
                || self.here(&at, &r.artist, &r.title).await?.is_some()
            {
                continue;
            }
            let album = NewWanted {
                at,
                better: false,
                title: r.title.clone(),
                artist: r.artist.clone(),
                date: r.release_date.clone(),
                songs: None,
                picture,
                followed: true,
            };
            if write(self.store, async |tx| tx.want_album(user, &album).await).await? {
                came += 1;
                there.push((album.artist, album.title));
            }
        }
        Ok(came)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::stream::{AlbumRef, ProviderId};
    use chorus_domain::user::UserName;
    use chorus_store::Store;
    use chorus_store::testutil::{add_file, artist, file, store};

    use super::*;
    use crate::Services;

    #[test]
    fn a_shop_is_asked_for_the_album_and_bandcamps_own_page_is_told() {
        let urls = |at: &str| shops(at, "AC/DC", "Back & Black").into_iter().map(|s| s.url).collect::<Vec<_>>();
        assert_eq!(
            urls("musicbrainz:x"),
            [
                "https://bandcamp.com/search?q=AC%20DC%20Back%20%26%20Black&item_type=a",
                "https://www.qobuz.com/us-en/search/albums/AC%20DC%20Back%20%26%20Black",
                "https://www.discogs.com/search/?q=AC%20DC%20Back%20%26%20Black&type=release",
            ]
        );
        let page = "https://somebody.bandcamp.com/album/one";
        let at = AlbumAt::Provider(AlbumRef::parse(ProviderId::Bandcamp, page).unwrap()).to_string();
        assert_eq!(urls(&at)[0], page);
    }

    async fn add(store: &Store, album: &str, numbers: &[u32], codec: Codec) {
        for n in numbers {
            let mut f = file(&format!("Sync/{album}/{n}.{}", codec.as_str()), &format!("{album} {n}"), *n, codec);
            f.tags.album = album.into();
            f.tags.artists = vec![artist("Burial")];
            f.tags.album_artists = vec![artist("Burial")];
            add_file(store, &f).await;
        }
    }

    async fn me(store: &Store) -> UserId {
        write(store, async |tx| tx.create_user(&UserName::parse("me").unwrap(), false).await).await.unwrap()
    }

    /// An album is whole, then lossless, and the list says each by itself.
    #[tokio::test]
    async fn an_album_is_crossed_off_once_it_is_here_as_wanted() {
        let (store, dir) = store().await;
        let me = me(&store).await;
        add(&store, "Untrue", &[1, 3], Codec::Opus).await;
        let art = crate::art::ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let key = chorus_auth::ServerKey::load_or_create(&dir.path().join("key")).unwrap();
        let nobody = crate::discover::Discover::none();
        let svc = Services::new(&store);
        let whole = svc.whole(&nobody, None, &art, &key);
        let id = svc.wanted().here("", "Burial", "Untrue").await.unwrap().unwrap();
        let at = AlbumAt::Ours(store.uid_of(id).await.unwrap().unwrap());

        let one = svc.wanted().want(&whole, me, &at, UnixMs(1)).await.unwrap();
        assert_eq!((one.have, one.songs, one.better, one.got), (2, Some(3), false, false));
        add(&store, "Untrue", &[2], Codec::Opus).await;
        let state = async || {
            let all = svc.wanted().albums(me).await.unwrap();
            all.iter().map(|w| (w.better, w.got)).collect::<Vec<_>>()
        };
        assert_eq!(state().await, [(false, true)]);

        svc.wanted().want(&whole, me, &at, UnixMs(1)).await.unwrap();
        assert_eq!(state().await, [(true, false)]);
        add(&store, "Untrue", &[1, 2, 3], Codec::Flac).await;
        assert_eq!(state().await, [(true, true)]);
        let again = svc.wanted().want(&whole, me, &at, UnixMs(1)).await;
        assert!(matches!(again, Err(ServiceError::Conflict(_))), "{again:?}");
    }

    /// New albums of a followed artist come once; singles, old music and what is here don't.
    #[tokio::test]
    async fn a_followed_artists_albums_come_by_themselves() {
        const BURIAL: &str = "11111111-1111-4111-8111-111111111111";
        let (store, _dir) = store().await;
        let me = me(&store).await;
        add(&store, "Untrue", &[1], Codec::Opus).await;
        let svc = Services::new(&store);
        let out = |n: u8, title: &str, artist: &str, mbid: &str, kind: &str, second: Option<&str>| FreshRelease {
            title: title.into(),
            artist: artist.into(),
            artist_mbids: vec![mbid.into()],
            release_date: Some("2026-12-21".into()),
            release_group_mbid: Some(format!("aaaaaaaa-0000-4000-8000-0000000000{n:02}")),
            kind: Some(kind.into()),
            second_kind: second.map(str::to_owned),
        };
        let other = "22222222-2222-4222-8222-222222222222";
        let fresh = [
            out(1, "New", "Burial", BURIAL, "Album", None),
            out(2, "A single", "Burial", BURIAL, "Single", None),
            out(3, "The hits", "Burial", BURIAL, "Album", Some("Compilation")),
            out(4, "Untrue", "Burial", BURIAL, "Album", None),
            out(5, "By another", "Burial", other, "Album", None),
            out(6, "By name", "Four Tet", other, "EP", None),
        ];
        assert_eq!(svc.wanted().new_albums(me, &fresh).await.unwrap(), 0);
        let at: ArtistAt = format!("musicbrainz:{BURIAL}").parse().unwrap();
        let burial = svc.wanted().follow(me, Some(&at), "Burial").await.unwrap();
        assert_eq!(burial.at, Some(at.to_string()));
        svc.wanted().follow(me, None, "Four Tet").await.unwrap();
        assert_eq!(svc.wanted().new_albums(me, &fresh).await.unwrap(), 2);
        assert_eq!(svc.wanted().new_albums(me, &fresh).await.unwrap(), 0);
        let all = svc.wanted().albums(me).await.unwrap();
        let mut titles: Vec<&str> = all.iter().map(|w| w.title.as_str()).collect();
        titles.sort_unstable();
        assert_eq!(titles, ["By name", "New"]);

        // Taken off, it stays off.
        svc.wanted().forget(me, all[0].id).await.unwrap();
        svc.wanted().unfollow(me, burial.id).await.unwrap();
        assert_eq!(svc.wanted().new_albums(me, &fresh).await.unwrap(), 0);
        assert_eq!(svc.wanted().albums(me).await.unwrap().len(), 1);
    }
}
