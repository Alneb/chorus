//! Who took part in a song and its album, as Discogs' public file says. Asked of the server: these people are no part of
//! the phone's copy of the library.

use std::sync::Arc;

use chorus_client_core::reads::Reads as _;
use chorus_domain::catalog::CreditRole;
use chorus_domain::id::RecordingUid;
use chorus_wire::catalog::{AlbumPeopleDto, PersonDto};

use crate::app::Chorus;
use crate::detail::{Did, Told};
use crate::shelf::capital;
use crate::views::{Place, Trouble};

#[uniffi::export]
impl Chorus {
    /// Each person once with everything they did; empty when nothing is known.
    pub async fn took_part(self: Arc<Self>, song: String) -> Result<Vec<Did>, Trouble> {
        let (live, id) = self.recorded(&song).await?;
        self.on_core(async move {
            let client = &live.session.client;
            let page = client.reads().recording(id).await.map_err(Trouble::of)?;
            let Some(on) = page.appearances.first() else { return Ok(Vec::new()) };
            client.api().album_people(on.edition).await.map(|said| people(said, id)).map_err(Trouble::of)
        })
        .await
    }
}

/// The song's own people first, then the album's; who recorded it after who made it.
fn people(said: AlbumPeopleDto, song: RecordingUid) -> Vec<Did> {
    let own = said.songs.into_iter().filter(|s| s.recording == song).flat_map(|s| s.people);
    let mut all: Vec<(PersonDto, Vec<String>, bool)> = Vec::new();
    for p in own.chain(said.album) {
        let (did, late) = (deed(&p), later(p.role));
        if let Some((_, deeds, all_late)) = all.iter_mut().find(|(known, ..)| known.name == p.name) {
            *all_late &= late;
            if !deeds.contains(&did) {
                deeds.push(did);
            }
        } else {
            all.push((p, vec![did], late));
        }
    }
    all.sort_by_key(|(.., late)| *late);
    let line = |(p, deeds, _): (PersonDto, Vec<String>, bool)| Did {
        told: Told { label: capital(&deeds.join(", ")), value: p.credited_as.unwrap_or(p.name), link: None },
        place: p.artist.map(|a| Place::Artist { id: a.to_string() }),
    };
    all.into_iter().map(line).collect()
}

/// "electric guitar", "producer", "engineer (recording)".
fn deed(p: &PersonDto) -> String {
    let what = p.what.as_deref().unwrap_or_default().to_lowercase();
    let role = p.role.as_str().replace('_', " ");
    match (p.role, what.as_str()) {
        (_, "") => role,
        (CreditRole::Performer, _) => what,
        _ => format!("{role} ({what})"),
    }
}

const fn later(role: CreditRole) -> bool {
    matches!(
        role,
        CreditRole::Producer | CreditRole::Engineer | CreditRole::Mixer | CreditRole::Mastering | CreditRole::Compiler
    )
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use chorus_wire::catalog::SongPeopleDto;

    use super::*;

    fn person(name: &str, role: CreditRole, what: &str) -> PersonDto {
        let what = (!what.is_empty()).then(|| what.to_owned());
        PersonDto { artist: None, name: name.into(), credited_as: None, role, what }
    }

    #[test]
    fn a_song_has_its_own_people_and_the_albums_each_once() {
        let song = Uid::from_u128(1);
        let of = |n, people| SongPeopleDto { recording: Uid::from_u128(n), people };
        let said = AlbumPeopleDto {
            discogs: Some(5),
            album: vec![person("Ana", CreditRole::Producer, ""), person("Jo", CreditRole::Performer, "Drums")],
            songs: vec![
                of(1, vec![person("Jo", CreditRole::Composer, ""), person("Kim", CreditRole::Engineer, "recording")]),
                of(2, vec![person("Lu", CreditRole::Performer, "Cello")]),
            ],
        };
        let lines: Vec<_> = people(said, song).into_iter().map(|d| (d.told.value, d.told.label)).collect();
        let is = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(lines, [is("Jo", "Composer, drums"), is("Kim", "Engineer (recording)"), is("Ana", "Producer")]);
    }
}
