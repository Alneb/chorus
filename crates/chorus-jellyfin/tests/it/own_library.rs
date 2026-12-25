//! Two people with a library each on one server [G-041]: a Jellyfin app shows its person's and no other.

use chorus_auth::password::hash_password;
use chorus_domain::audio::Codec;
use chorus_domain::user::UserName;
use chorus_services::discover::Discover;
use chorus_store::testutil::{artist, file};

use crate::http::{PW, World, id, names, world_over};

/// Ben beside the owner of [`world_over`], with "Marrow" by Dov.
async fn ben(w: &World) {
    let library = w.store.add_library("Ben's").await.unwrap();
    let mut tx = w.store.write().await.unwrap();
    let ben = tx.create_user(&UserName::parse("ben").unwrap(), false).await.unwrap();
    tx.set_password_hash(ben, Some(&hash_password(PW).unwrap())).await.unwrap();
    assert!(tx.use_library(ben, library).await.unwrap());
    let folder = tx.add_dir_of(Some(library), "/libraries/ben", "Ben").await.unwrap();
    tx.commit().await.unwrap();
    let scan = w.store.begin_scan(folder).await.unwrap();
    let mut f = file("Dov/Marrow.opus", "Marrow", 1, Codec::Opus);
    (f.tags.album, f.tags.artists, f.tags.album_artists) =
        ("Marrow LP".to_owned(), vec![artist("Dov")], vec![artist("Dov")]);
    f.tags.genres = vec!["Folk".to_owned()];
    let mut tx = w.store.write().await.unwrap();
    tx.upsert_local_file(&f, scan).await.unwrap();
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn an_app_shows_ones_own_library_alone() {
    let mut w = world_over(Discover::none()).await;
    ben(&w).await;
    // The search of a test is made once, at the start.
    w.restart(Discover::none()).await;
    let (auth, me) = w.sign_in_as("ben").await;
    let of = |kind: &str| format!("/Users/{me}/Items?IncludeItemTypes={kind}&Recursive=true&SortBy=SortName");
    let songs = w.get(&of("Audio"), &auth).await;
    assert_eq!((names(&songs), &songs["TotalRecordCount"]), (vec!["Marrow"], &serde_json::json!(1)));
    let marrow = id(&songs["Items"][0]).to_owned();
    for (path, says) in [
        (of("MusicAlbum"), "Marrow LP"),
        ("/Artists".to_owned(), "Dov"),
        ("/Artists/AlbumArtists".to_owned(), "Dov"),
        ("/Genres".to_owned(), "Folk"),
        ("/Items/Latest".to_owned(), "Marrow LP"),
        ("/Items/Filters?IncludeItemTypes=Audio".to_owned(), "Folk"),
        (format!("/Items/{marrow}/InstantMix?Limit=10"), "Marrow"),
        ("/Items?SearchTerm=marrow&IncludeItemTypes=Audio,MusicAlbum".to_owned(), "Marrow"),
        ("/Items?SearchTerm=odessa&IncludeItemTypes=Audio,MusicAlbum,MusicArtist".to_owned(), ""),
        ("/Items?SearchTerm=swim&IncludeItemTypes=Audio,MusicAlbum,MusicArtist".to_owned(), ""),
        (format!("/Users/{me}/Views"), ""),
    ] {
        let text = w.get(&path, &auth).await.to_string();
        assert!(text.contains(says), "{path}: {text}");
        for others in ["Odessa", "Swim", "Andorra", "\"Eli\"", "\"Sun\"", "House", "\"Pop\""] {
            assert!(!text.contains(others), "{path} names {others} of another library: {text}");
        }
    }
    // And the owner is told nothing of his.
    let (auth, me) = w.sign_in().await;
    let hers = w.get(&format!("/Users/{me}/Items?IncludeItemTypes=Audio&Recursive=true"), &auth).await;
    assert_eq!(hers["TotalRecordCount"], 3, "{hers}");
    assert!(!hers.to_string().contains("Marrow"));
}
