//! A gate with an Authelia, both on this computer: the gate at `/`, Authelia at `/auth`. And a key made of nothing.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

use crate::{
    Cancel, Http, KeyNotice, KeyQuestion, KeyTrouble, Person, Pin, PinWanted, Reply, Request, ReqwestHttp,
    SecurityKeys, Signed,
};

/// The https address [`Https`] gives the fake.
pub const SAFE: &str = "https://auth.example.com";

#[derive(Clone)]
pub struct Asked {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Value,
}

impl Asked {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }
}

pub struct Said {
    pub status: u16,
    pub body: String,
    pub headers: Vec<(&'static str, String)>,
}

pub fn said(status: u16, body: &str) -> Said {
    Said { status, body: body.to_owned(), headers: Vec::new() }
}

pub fn ok(data: &str) -> Said {
    said(200, &format!(r#"{{"status":"OK","data":{data}}}"#))
}

pub fn no() -> Said {
    said(401, r#"{"status":"KO","message":"Authentication failed. Check your credentials."}"#)
}

impl Said {
    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }
}

pub struct Fake {
    pub at: String,
    pub asked: Arc<Mutex<Vec<Asked>>>,
}

impl Fake {
    /// With the usual gate, [`sent`].
    pub fn new(api: impl Fn(&Asked) -> Said + Send + 'static) -> Self {
        Self::behind(sent, api)
    }

    pub fn behind(
        gate: impl Fn(&Asked, &str) -> Said + Send + 'static,
        api: impl Fn(&Asked) -> Said + Send + 'static,
    ) -> Self {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", socket.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (here, all) = (at.clone(), asked.clone());
        // It ends with the test's process.
        thread::spawn(move || {
            for stream in socket.incoming().flatten() {
                let Some(mut one) = read(&stream) else { continue };
                all.lock().unwrap().push(one.clone());
                let answer = match one.path.strip_prefix("/auth/api/").map(str::to_owned) {
                    Some(path) => {
                        one.path = path;
                        api(&one)
                    }
                    None => gate(&one, &here),
                };
                write(&stream, &answer);
            }
        });
        Self { at, asked }
    }

    pub fn last(&self, path: &str) -> Asked {
        self.asked.lock().unwrap().iter().rfind(|it| it.path.ends_with(path)).unwrap().clone()
    }
}

fn read(stream: &TcpStream) -> Option<Asked> {
    let mut input = BufReader::new(stream);
    let mut line = String::new();
    input.read_line(&mut line).ok()?;
    let mut first = line.split(' ').map(str::to_owned);
    let (method, path) = (first.next()?, first.next()?);
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        input.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(':') else { break };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let mut body = vec![0; headers.get("content-length").map_or(0, |it| it.parse().unwrap())];
    input.read_exact(&mut body).ok()?;
    Some(Asked { method, path, headers, body: serde_json::from_slice(&body).unwrap_or_default() })
}

fn write(mut stream: &TcpStream, said: &Said) {
    let mut lines = vec![format!("HTTP/1.1 {} X", said.status), format!("Content-Length: {}", said.body.len())];
    lines.push("Connection: close".to_owned());
    lines.extend(said.headers.iter().map(|(name, value)| format!("{name}: {value}")));
    let _ = stream.write_all(format!("{}\r\n\r\n{}", lines.join("\r\n"), said.body).as_bytes());
}

/// As the gates that send only a browser to the login.
pub fn sent(asked: &Asked, at: &str) -> Said {
    if asked.header("sec-fetch-mode").is_empty() {
        return said(401, "");
    }
    let back: String = url::form_urlencoded::byte_serialize(format!("{at}{}", asked.path).as_bytes()).collect();
    said(302, "").with("Location", format!("{at}/auth/?rd={back}&rm=GET"))
}

pub fn http() -> Arc<dyn Http> {
    Arc::new(ReqwestHttp::new("example/1.0").unwrap())
}

/// Reaches a fake as if it stood at [`SAFE`].
pub struct Https {
    at: String,
    inner: ReqwestHttp,
}

impl Https {
    pub fn to(fake: &Fake) -> Arc<dyn Http> {
        Arc::new(Self { at: fake.at.clone(), inner: ReqwestHttp::new("example/1.0").unwrap() })
    }
}

impl Http for Https {
    fn send(&self, mut request: Request) -> Reply<'_> {
        Box::pin(async move {
            request.url = request.url.replace(SAFE, &self.at);
            let mut answer = self.inner.send(request).await?;
            answer.location = answer.location.map(|it| it.replace(&self.at, SAFE));
            Ok(answer)
        })
    }
}

/// A key with the PIN 1234 and eight tries.
pub struct FakeKey {
    pub id: Vec<u8>,
    pub asked: Mutex<Vec<KeyQuestion>>,
}

impl FakeKey {
    pub fn new(id: &[u8]) -> Self {
        Self { id: id.to_vec(), asked: Mutex::new(Vec::new()) }
    }
}

impl SecurityKeys for FakeKey {
    fn sign(&self, question: &KeyQuestion, person: &mut dyn Person, cancel: &Cancel) -> Result<Signed, KeyTrouble> {
        self.asked.lock().unwrap().push(question.clone());
        person.notice(KeyNotice::Looking);
        let mut wanted = PinWanted { wrong: false, tries_left: None };
        for left in (0..8).rev() {
            match person.pin(wanted) {
                None => return Err(KeyTrouble::Cancelled),
                Some(typed) if typed.as_str() == "1234" => break,
                Some(_) if left == 0 => return Err(KeyTrouble::PinBlocked),
                Some(_) => wanted = PinWanted { wrong: true, tries_left: Some(left) },
            }
        }
        person.notice(KeyNotice::Touch);
        if cancel.is_cancelled() {
            return Err(KeyTrouble::Cancelled);
        }
        Ok(Signed {
            credential_id: self.id.clone(),
            authenticator_data: b"data".to_vec(),
            signature: b"signature".to_vec(),
            user_handle: None,
            app_id_used: None,
        })
    }
}

/// Types what it was given, one after another, then gives up.
#[derive(Default)]
pub struct FakePerson {
    pub types: VecDeque<&'static str>,
    pub notices: Vec<KeyNotice>,
    pub pins: Vec<PinWanted>,
    pub names: Vec<String>,
    pub picks: Option<usize>,
    /// Called at every notice.
    pub cancels: Option<Cancel>,
}

impl FakePerson {
    pub fn typing(pins: &[&'static str]) -> Self {
        Self { types: pins.iter().copied().collect(), ..Self::default() }
    }
}

impl Person for FakePerson {
    fn notice(&mut self, notice: KeyNotice) {
        self.notices.push(notice);
        if let Some(cancel) = &self.cancels {
            cancel.cancel();
        }
    }

    fn pin(&mut self, wanted: PinWanted) -> Option<Pin> {
        self.pins.push(wanted);
        self.types.pop_front().map(Pin::new)
    }

    fn account(&mut self, names: &[String]) -> Option<usize> {
        self.names = names.to_vec();
        self.picks
    }
}
