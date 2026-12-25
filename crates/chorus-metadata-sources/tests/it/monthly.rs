//! Discogs' monthly file from a local server that breaks off.

use std::io::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chorus_domain::retry::RetryClass;
use chorus_metadata::people::Album;
use chorus_metadata_sources::discogs::monthly::{Monthly, Patience};
use flate2::Compression;
use flate2::write::GzEncoder;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

/// No pauses, and a file may be small.
const HASTY: Patience = Patience { wait: Duration::ZERO, least: 1 };

const PAGE: &str = r#"<a href="?prefix=data/2026/discogs_20261101_artists.xml.gz">a</a>
<a href="?download=x">discogs_20261101_releases.xml.gz</a> <a>discogs_20261201_releases.xml.gz</a> discogs_CHECKSUM"#;

/// Answers each request with `file`, from the byte asked for on, and hangs up after `piece` bytes.
async fn breaking(file: Vec<u8>, piece: usize) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(socket.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap().to_lowercase();
            let range = head.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()).map(str::to_owned);
            seen.lock().unwrap().push(range.clone().unwrap_or_default());
            let from: usize = range.as_ref().map_or(0, |r| r.parse().unwrap());
            // The list of files comes whole.
            let (rest, piece) =
                if head.contains("prefix=") { (PAGE.as_bytes(), PAGE.len()) } else { (&file[from..], piece) };
            let status = if range.is_some() { "206 Partial Content" } else { "200 OK" };
            let len = rest.len();
            let answer =
                format!("HTTP/1.1 {status}\r\netag: \"one\"\r\ncontent-length: {len}\r\nconnection: close\r\n\r\n");
            socket.write_all(answer.as_bytes()).await.unwrap();
            socket.write_all(&rest[..rest.len().min(piece)]).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });
    (base, asked)
}

fn packed(text: &str) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::none());
    gz.write_all(text.as_bytes()).unwrap();
    gz.finish().unwrap()
}

fn album() -> Vec<Album> {
    let songs = vec![(1, "Ebb".to_owned())];
    vec![Album { id: 9, artist: "Quays".into(), title: "Low Water".into(), barcode: None, songs }]
}

const FILE: &str = "<releases><release id=\"5\" status=\"Accepted\"><artists><artist><id>2</id><name>Quays</name></artist></artists>\
    <title>Low Water</title><extraartists><artist><id>3</id><name>Ana</name><role>Producer</role></artist></extraartists>\
    <tracklist><track><position>1</position><title>Ebb</title></track></tracklist></release>\n</releases>";

#[tokio::test]
async fn a_file_that_breaks_off_is_read_on_from_there() {
    let file = packed(FILE);
    let len = file.len();
    let (base, asked) = breaking(file, 100).await;
    let monthly = Monthly::new(&base, "chorus-test", HASTY).unwrap();
    assert_eq!(monthly.newest(2026).await.unwrap().as_deref(), Some("20261201"));
    let found = monthly.read("20261201", album()).await.unwrap();
    assert_eq!((found.len(), found[0].edition, found[0].people[0].name.as_str()), (1, 5, "Ana"));
    let asked = asked.lock().unwrap().clone();
    assert_eq!(asked[..4], ["", "", "100", "200"], "{len} bytes, 100 at a time");
}

#[tokio::test]
async fn a_file_cut_short_replaces_nothing() {
    let mut file = packed(FILE);
    file.truncate(file.len() - 20);
    let (base, _) = breaking(file, usize::MAX).await;
    let failed = Monthly::new(&base, "chorus-test", HASTY).unwrap().read("20261201", album()).await.unwrap_err();
    assert_eq!(failed.class, RetryClass::Permanent, "{failed}");

    // Whole, but with far fewer releases than the real one has.
    let (base, _) = breaking(packed(FILE), usize::MAX).await;
    let failed =
        Monthly::new(&base, "chorus-test", Patience::default()).unwrap().read("20261201", album()).await.unwrap_err();
    assert!(failed.message.contains("only 1 releases"), "{failed}");
}
