//! Covers on the terminal (TUI.md §Cover art): which protocol ([`detect`]: ratatui-image's
//! query plus our own reading of its answer, or `tui.toml`'s `art`), the decoded covers and their
//! encoded forms, and what the cover column draws this frame. Fetching, caching on disk and the
//! accent are client-core's (`cover`, `accent`); this is only the terminal side.
//!
//! **Rendering guards** (no flicker, no leftover pixels; each written up in TUI.md):
//! 1. An image is encoded once per (cover, cell size), off the event loop, and drawn with the
//!    stateless `Image` widget: an unchanged frame has the same cells, ratatui's diff sends
//!    nothing, so sixel data isn't re-sent (no flicker, no CPU per frame).
//! 2. The whole cover box is painted every frame (blank cells first, the image on top): when a
//!    smaller image or none replaces a bigger one, the cells the old one covered are written as
//!    text, which erases its pixels.
//! 3. While the wanted cover loads, the last image stays only if it was encoded for the same
//!    size (fast scrolling doesn't flash); a resize never reuses an image of the old size.
//! 4. A popup hides the image (a placeholder instead): text drawn over sixel pixels and then
//!    removed would leave a hole, and an image can't be dimmed. Closing the popup redraws it.
//! 5. The column sits at the same place in every view, so switching views never moves it.
//!
//! **Work limits** (session 012, "it takes a long time to load"): at most [`MAX_LOADS`] loads
//! and [`MAX_ENCODES`] encodes run at once, and only for what a frame shows (or what plays, for
//! MPRIS). Scrolling past twenty albums no longer queues twenty downloads ahead of the one the
//! selection stops on: a frame over the limit asks nothing, and the next frame (every finished
//! load or encode is an event, and every event redraws) asks for whatever shows then.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chorus_client_core::cover::{Cover, NEGATIVE_FOR};
use chorus_domain::id::ReleaseUid;
use image::DynamicImage;
use ratatui::layout::Size;
use ratatui_image::picker::{Capability, Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use ratatui_image::{FilterType, FontSize, Resize};

use crate::config;

/// Decoded covers kept in memory (each at most `cover::MAX_EDGE` a side: ~3 MB).
const KEEP_DECODED: usize = 24;
/// Encoded images kept (a few sizes of the last few covers).
const KEEP_ENCODED: usize = 8;
/// A cover that failed to load (offline, a server error) is asked again after this.
pub const RETRY_AFTER: Duration = Duration::from_secs(30);
/// Loads (disk or server) at once.
pub const MAX_LOADS: usize = 3;
/// Encodes (CPU) at once.
pub const MAX_ENCODES: usize = 2;
/// Terminals whose `TERM` (first `-` part) or `TERM_PROGRAM` names a sixel terminal that draws
/// ours correctly (ratatui-image's compatibility matrix), for when the query isn't answered.
/// Konsole is recognised by `KONSOLE_VERSION` instead (it sets `TERM=xterm-256color`).
const SIXEL_TERMS: [&str; 2] = ["foot", "mlterm"];

/// What the column should do this frame.
#[derive(Clone)]
pub enum Show {
    Image(Arc<Protocol>),
    /// Nothing to show (no cover, art off, still loading): blank or a note.
    Placeholder,
}

/// Work the art state wants done (run by `Services`, answered with events).
#[derive(Clone)]
pub enum Request {
    Load(ReleaseUid),
    Encode { edition: ReleaseUid, size: Size, cover: Arc<Cover> },
}

/// Where an edition's load stands (absent: never asked, or evicted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    Loading,
    /// The server has no cover (believed for `NEGATIVE_FOR`, like client-core's `.none`).
    Missing(Instant),
    /// Offline or an error: asked again after [`RETRY_AFTER`].
    Failed(Instant),
}

/// Why covers draw the way they do: logged at start, shown in Settings, and as a notice when
/// `auto` ends on half-blocks (owner, session 012: never fall back silently).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// `art = "off"`.
    Off,
    /// `art = "…"` in `tui.toml`.
    Configured(ProtocolType),
    /// The terminal answered the query and ratatui-image picked this.
    Answered(ProtocolType),
    /// Konsole: ratatui-image never offers sixel there (its bugs: an extra cleared cell to the
    /// right, other images to the right erased). One cover with a gap to its right avoids both.
    KonsoleSixel,
    /// `TERM`/`TERM_PROGRAM` names a sixel terminal and the query wasn't answered.
    TermHint(String),
    /// The query got no usable answer (ratatui-image's error, or a timeout).
    NoAnswer(String),
    /// The terminal answered without sixel, kitty or iTerm2.
    NoGraphics,
    /// Graphics would work but neither the query nor the window size gives the cell size in
    /// pixels, so an image would be drawn at the wrong size.
    NoCellSize,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Off => f.write_str("art = \"off\" in tui.toml"),
            Self::Configured(p) => write!(f, "art = \"{}\" in tui.toml", config_name(*p)),
            Self::Answered(p) => write!(f, "the terminal answered: {}", protocol_name(*p)),
            Self::KonsoleSixel => {
                f.write_str("Konsole: sixel (ratatui-image skips it; one cover column avoids its bugs)")
            }
            Self::TermHint(t) => write!(f, "{t} has sixel (the terminal didn't answer the query)"),
            Self::NoAnswer(e) => write!(f, "the terminal didn't answer the graphics query ({e})"),
            Self::NoGraphics => f.write_str("the terminal reports no sixel, kitty or iTerm2 graphics"),
            Self::NoCellSize => f.write_str("the terminal doesn't report its cell size in pixels"),
        }
    }
}

/// The protocol chosen at start and why.
#[derive(Debug, Clone)]
pub struct Detection {
    /// `None`: no covers.
    pub picker: Option<Picker>,
    pub reason: Reason,
}

impl Default for Detection {
    fn default() -> Self {
        Self { picker: None, reason: Reason::Off }
    }
}

impl Detection {
    /// A fixed picker (tests, `--art` overrides): `Configured` with its protocol.
    pub fn fixed(picker: Picker) -> Self {
        let reason = Reason::Configured(picker.protocol_type());
        Self { picker: Some(picker), reason }
    }

    /// The one-time notice when `auto` fell back to half-blocks: what happened and the fix.
    pub fn fallback_notice(&self) -> Option<String> {
        let blocky = self.picker.as_ref().is_some_and(|p| p.protocol_type() == ProtocolType::Halfblocks);
        let auto = !matches!(self.reason, Reason::Configured(_) | Reason::Off);
        (blocky && auto).then(|| {
            format!(
                "cover art: half-blocks — {}; set art = \"sixel\" in tui.toml if the terminal has sixel",
                self.reason
            )
        })
    }
}

/// What the terminal query found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub protocol: ProtocolType,
    /// The cell size the terminal reported (`CSI 16 t`), if it did.
    pub cell: Option<(u16, u16)>,
}

/// The environment hints [`decide`] reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Env {
    /// `KONSOLE_VERSION` is set.
    pub konsole: bool,
    pub term: Option<String>,
    pub term_program: Option<String>,
}

impl Env {
    fn from_process() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Self { konsole: var("KONSOLE_VERSION").is_some(), term: var("TERM"), term_program: var("TERM_PROGRAM") }
    }

    /// The sixel terminal `TERM` or `TERM_PROGRAM` names, if any (`TERM=foot-extra` → foot).
    fn sixel_term(&self) -> Option<String> {
        let named = |v: &Option<String>, var: &str| {
            let v = v.as_deref()?;
            let head = v.split('-').next().unwrap_or(v).to_ascii_lowercase();
            SIXEL_TERMS.contains(&head.as_str()).then(|| format!("{var}={v}"))
        };
        named(&self.term, "TERM").or_else(|| named(&self.term_program, "TERM_PROGRAM"))
    }
}

/// The choice: a protocol (`None`: off), the cell size to encode for, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub protocol: Option<ProtocolType>,
    pub cell: Option<(u16, u16)>,
    pub reason: Reason,
}

/// Pick the protocol from the query's answer (or its error), the environment and the window's
/// pixel size (pure; [`detect`] gathers the inputs).
pub fn decide(
    choice: config::Art,
    answer: &Result<Answer, String>,
    env: &Env,
    window_cell: Option<(u16, u16)>,
) -> Decision {
    let cell = answer.as_ref().ok().and_then(|a| a.cell).or(window_cell);
    let forced = |p: ProtocolType| Decision { protocol: Some(p), cell, reason: Reason::Configured(p) };
    let blocks = |reason: Reason| Decision { protocol: Some(ProtocolType::Halfblocks), cell, reason };
    match choice {
        config::Art::Off => return Decision { protocol: None, cell, reason: Reason::Off },
        config::Art::Halfblocks => return forced(ProtocolType::Halfblocks),
        config::Art::Sixel => return forced(ProtocolType::Sixel),
        config::Art::Kitty => return forced(ProtocolType::Kitty),
        config::Art::Iterm2 => return forced(ProtocolType::Iterm2),
        config::Art::Auto => {}
    }
    if let Ok(a) = answer
        && a.protocol != ProtocolType::Halfblocks
    {
        return Decision { protocol: Some(a.protocol), cell, reason: Reason::Answered(a.protocol) };
    }
    // ratatui-image settled on half-blocks: see whether we know better.
    let hint = if env.konsole { Some(Reason::KonsoleSixel) } else { env.sixel_term().map(Reason::TermHint) };
    match (hint, cell, answer) {
        (Some(reason), Some(_), _) => Decision { protocol: Some(ProtocolType::Sixel), cell, reason },
        (Some(_), None, _) => blocks(Reason::NoCellSize),
        (None, _, Err(e)) => blocks(Reason::NoAnswer(e.clone())),
        (None, _, Ok(_)) => blocks(Reason::NoGraphics),
    }
}

/// Pick the protocol before the terminal enters raw mode and before anything reads stdin
/// (ratatui-image asks the terminal with escape sequences and reads its answer). Logs the
/// choice, the cell size and the reason.
pub fn detect(choice: config::Art) -> Detection {
    match choice {
        config::Art::Off => return Detection::default(),
        // No query needed: half-blocks don't depend on the cell size.
        config::Art::Halfblocks => {
            return Detection {
                picker: Some(Picker::halfblocks()),
                reason: Reason::Configured(ProtocolType::Halfblocks),
            };
        }
        _ => {}
    }
    let started = Instant::now();
    let queried = Picker::from_query_stdio();
    let query_ms = started.elapsed().as_millis();
    let answer = queried
        .as_ref()
        .map(|p| Answer { protocol: p.protocol_type(), cell: reported_cell(p) })
        .map_err(ToString::to_string);
    let env = Env::from_process();
    let window = window_cell();
    let d = decide(choice, &answer, &env, window);
    tracing::info!(
        ?choice, query_ms, ?answer, ?env, ?window, protocol = ?d.protocol, cell = ?d.cell, reason = %d.reason,
        "cover art protocol"
    );
    let picker = d.protocol.map(|protocol| {
        if protocol == ProtocolType::Halfblocks {
            return Picker::halfblocks();
        }
        // The queried picker when it knows the right cell size (it keeps tmux and kitty
        // details); else one built for the size we found.
        let mut p = match (queried, d.cell) {
            (Ok(q), Some(c)) if reported_cell(&q) == Some(c) => q,
            (_, c) => {
                let (w, h) = c.unwrap_or((10, 20));
                #[allow(deprecated)] // the only constructor that takes a cell size we measured ourselves
                Picker::from_fontsize(FontSize::new(w, h))
            }
        };
        p.set_protocol_type(protocol);
        p
    });
    Detection { picker, reason: d.reason }
}

/// The cell size the terminal reported to the query (ratatui-image falls back to a guess when
/// it didn't, which must not count as known).
fn reported_cell(p: &Picker) -> Option<(u16, u16)> {
    p.capabilities().iter().find_map(|c| match c {
        Capability::CellSize(Some(s)) => Some(*s),
        _ => None,
    })
}

/// The cell size from the window's pixel size (`TIOCGWINSZ`), when the terminal fills it in.
fn window_cell() -> Option<(u16, u16)> {
    let w = crossterm::terminal::window_size().ok()?;
    (w.width > 0 && w.height > 0 && w.columns > 0 && w.rows > 0).then(|| (w.width / w.columns, w.height / w.rows))
}

pub const fn protocol_name(p: ProtocolType) -> &'static str {
    match p {
        ProtocolType::Halfblocks => "half-blocks",
        ProtocolType::Sixel => "sixel",
        ProtocolType::Kitty => "kitty",
        ProtocolType::Iterm2 => "iTerm2",
    }
}

/// The `tui.toml` spelling.
const fn config_name(p: ProtocolType) -> &'static str {
    match p {
        ProtocolType::Halfblocks => "halfblocks",
        ProtocolType::Sixel => "sixel",
        ProtocolType::Kitty => "kitty",
        ProtocolType::Iterm2 => "iterm2",
    }
}

#[derive(Default)]
pub struct Art {
    picker: Option<Picker>,
    reason: Option<Reason>,
    decoded: Vec<Arc<Cover>>,
    loads: HashMap<ReleaseUid, Load>,
    encoded: Vec<((ReleaseUid, Size), Arc<Protocol>)>,
    encoding: HashSet<(ReleaseUid, Size)>,
    /// Encodes that failed (the same image at the same size would fail again).
    unencodable: HashSet<(ReleaseUid, Size)>,
    last: Option<((ReleaseUid, Size), Arc<Protocol>)>,
    /// The edition the last frame wanted to show.
    shown: Option<ReleaseUid>,
}

// ratatui-image's `Protocol` has no `Debug`.
impl fmt::Debug for Show {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(p) => write!(f, "Image({:?})", p.size()),
            Self::Placeholder => f.write_str("Placeholder"),
        }
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(e) => write!(f, "Load({e})"),
            Self::Encode { edition, size, .. } => write!(f, "Encode({edition}, {size:?})"),
        }
    }
}

impl fmt::Debug for Art {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Art")
            .field("protocol", &self.protocol())
            .field("decoded", &self.decoded.len())
            .field("encoded", &self.encoded.len())
            .finish_non_exhaustive()
    }
}

impl Art {
    pub fn new(detection: Detection) -> Self {
        Self { picker: detection.picker, reason: Some(detection.reason), ..Self::default() }
    }

    /// "sixel", "half-blocks", "off".
    pub fn protocol(&self) -> &'static str {
        self.picker.as_ref().map_or("off", |p| protocol_name(p.protocol_type()))
    }

    /// Why that protocol (Settings shows it).
    pub fn reason(&self) -> Option<&Reason> {
        self.reason.as_ref()
    }

    /// The cell size images are encoded for, in pixels.
    pub fn cell(&self) -> Option<(u16, u16)> {
        self.picker.as_ref().map(|p| (p.font_size().width, p.font_size().height))
    }

    pub const fn enabled(&self) -> bool {
        self.picker.is_some()
    }

    /// The decoded cover of `edition`, if loaded.
    pub fn cover(&self, edition: ReleaseUid) -> Option<&Arc<Cover>> {
        self.decoded.iter().find(|c| c.edition == edition)
    }

    /// A load of `edition` if it is needed and allowed now (not loaded, not loading, not a
    /// known miss, not cooling down after a failure, under [`MAX_LOADS`]). Works with art off
    /// too: MPRIS wants the playing cover whatever the terminal draws.
    pub fn want(&mut self, edition: ReleaseUid) -> Option<Request> {
        if self.cover(edition).is_some() {
            return None;
        }
        match self.loads.get(&edition) {
            Some(Load::Loading) => return None,
            Some(Load::Missing(t)) if t.elapsed() < NEGATIVE_FOR => return None,
            Some(Load::Failed(t)) if t.elapsed() < RETRY_AFTER => return None,
            Some(Load::Missing(_) | Load::Failed(_)) | None => {}
        }
        if self.in_flight_loads() >= MAX_LOADS {
            return None;
        }
        self.loads.insert(edition, Load::Loading);
        Some(Request::Load(edition))
    }

    fn in_flight_loads(&self) -> usize {
        self.loads.values().filter(|l| **l == Load::Loading).count()
    }

    /// Whether the shown cover waits on a failure's cooldown: the loop keeps ticking so the
    /// retry happens without a key press.
    pub fn waiting(&self) -> bool {
        self.shown.is_some_and(|e| matches!(self.loads.get(&e), Some(Load::Failed(_))))
    }

    /// What to draw for `edition` in a box of `size` cells, and the work that would make it
    /// drawable (to run now).
    pub fn frame(&mut self, edition: Option<ReleaseUid>, size: Size) -> (Show, Option<Request>) {
        let Some(edition) = edition.filter(|_| self.picker.is_some() && size.width > 1 && size.height > 1) else {
            self.shown = None;
            return (Show::Placeholder, None);
        };
        self.shown = Some(edition);
        let key = (edition, size);
        if let Some((_, p)) = self.encoded.iter().find(|(k, _)| *k == key) {
            let p = p.clone();
            self.last = Some((key, p.clone()));
            return (Show::Image(p), None);
        }
        let request = match self.cover(edition).cloned() {
            Some(_) if self.unencodable.contains(&key) => return (Show::Placeholder, None),
            Some(cover) if !self.encoding.contains(&key) && self.encoding.len() < MAX_ENCODES => {
                self.encoding.insert(key);
                Some(Request::Encode { edition, size, cover })
            }
            // Encoding already, or the encoder is busy: the finished one's event redraws.
            Some(_) => None,
            None if matches!(self.loads.get(&edition), Some(Load::Missing(t)) if t.elapsed() < NEGATIVE_FOR) => {
                return (Show::Placeholder, None);
            }
            None => self.want(edition),
        };
        // Guard 3: keep the last image while loading only at the same size.
        let keep = self.last.as_ref().filter(|((_, s), _)| *s == size).map(|(_, p)| Show::Image(p.clone()));
        (keep.unwrap_or(Show::Placeholder), request)
    }

    /// A load finished.
    pub fn loaded(&mut self, edition: ReleaseUid, result: Result<Option<Arc<Cover>>, String>) {
        match result {
            Ok(Some(c)) => {
                self.loads.remove(&edition);
                self.decoded.retain(|d| d.edition != edition);
                self.decoded.push(c);
                if self.decoded.len() > KEEP_DECODED {
                    self.decoded.remove(0);
                }
            }
            Ok(None) => drop(self.loads.insert(edition, Load::Missing(Instant::now()))),
            Err(e) => {
                tracing::warn!(%edition, error = %e, "cover not loaded (asked again in {} s)", RETRY_AFTER.as_secs());
                self.loads.insert(edition, Load::Failed(Instant::now()));
            }
        }
    }

    /// An encode finished.
    pub fn encoded(&mut self, edition: ReleaseUid, size: Size, result: Result<Protocol, String>) {
        self.encoding.remove(&(edition, size));
        match result {
            Ok(p) => {
                self.encoded.push(((edition, size), Arc::new(p)));
                if self.encoded.len() > KEEP_ENCODED {
                    self.encoded.remove(0);
                }
            }
            Err(e) => {
                tracing::warn!(%edition, ?size, error = %e, "cover not encoded");
                self.unencodable.insert((edition, size));
            }
        }
    }

    /// Forget images of other sizes (after a resize; they would only overflow).
    pub fn resized(&mut self) {
        self.last = None;
    }

    /// The encoder for a request, to run off the event loop.
    pub fn encoder(&self) -> Option<Picker> {
        self.picker.clone()
    }
}

/// Square-crop (covers fill the same box), scale to the box, encode. The source is client-core's
/// decoded cover (at most `cover::MAX_EDGE` a side), never the accent's thumbnail.
pub fn encode(picker: &Picker, image: &DynamicImage, size: Size) -> Result<Protocol, String> {
    let (wide, tall) = (image.width(), image.height());
    let edge = wide.min(tall);
    let square = image.crop_imm((wide - edge) / 2, (tall - edge) / 2, edge, edge);
    picker.new_protocol(square, size, Resize::Scale(Some(FilterType::Triangle))).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use config::Art as Choice;

    fn cover(n: u128) -> Arc<Cover> {
        Arc::new(Cover {
            edition: ReleaseUid::from_u128(n),
            image: DynamicImage::new_rgb8(40, 40),
            path: format!("/covers/{n}.jpg").into(),
            pick: None,
        })
    }

    fn art() -> Art {
        Art::new(Detection::fixed(Picker::halfblocks()))
    }

    const BOX: Size = Size { width: 10, height: 5 };

    /// Back-date a failure or a miss, as if `by` had passed.
    fn age(art: &mut Art, edition: ReleaseUid, by: Duration) {
        let then = Instant::now().checked_sub(by).unwrap();
        if let Some(l @ (Load::Failed(_) | Load::Missing(_))) = art.loads.get_mut(&edition) {
            *l = match *l {
                Load::Failed(_) => Load::Failed(then),
                _ => Load::Missing(then),
            };
        }
    }

    /// The owner's "it doesn't load always": a transient error is asked again after the
    /// cooldown (not cached as "no cover"), and the loop ticks meanwhile so it happens alone.
    #[test]
    fn a_failed_load_is_retried_after_the_cooldown() {
        let mut a = art();
        let e = ReleaseUid::from_u128(1);
        assert!(matches!(a.frame(Some(e), BOX), (Show::Placeholder, Some(Request::Load(x))) if x == e));
        assert!(a.frame(Some(e), BOX).1.is_none(), "one load at a time per edition");
        a.loaded(e, Err("connection refused".into()));
        assert!(a.frame(Some(e), BOX).1.is_none(), "cooling down");
        assert!(a.waiting(), "the loop keeps ticking for the retry");
        age(&mut a, e, RETRY_AFTER);
        assert!(matches!(a.frame(Some(e), BOX).1, Some(Request::Load(_))));
    }

    /// "No cover" is believed for an hour, then asked again (a rescan may have found one).
    #[test]
    fn a_missing_cover_is_asked_again_later() {
        let mut a = art();
        let e = ReleaseUid::from_u128(1);
        a.frame(Some(e), BOX);
        a.loaded(e, Ok(None));
        assert!(matches!(a.frame(Some(e), BOX), (Show::Placeholder, None)));
        assert!(!a.waiting());
        age(&mut a, e, NEGATIVE_FOR);
        assert!(matches!(a.frame(Some(e), BOX).1, Some(Request::Load(_))));
    }

    /// Scrolling fast: only `MAX_LOADS` loads run; once one finishes, the next frame asks for
    /// what shows then, not for everything scrolled past.
    #[test]
    fn loads_are_bounded_and_follow_the_selection() {
        let mut a = art();
        let asked: Vec<_> = (1..=6).filter_map(|n| a.frame(Some(ReleaseUid::from_u128(n)), BOX).1).collect();
        assert_eq!(asked.len(), MAX_LOADS);
        let stop = ReleaseUid::from_u128(9);
        assert!(a.frame(Some(stop), BOX).1.is_none(), "over the limit: nothing asked yet");
        a.loaded(ReleaseUid::from_u128(1), Ok(Some(cover(1))));
        assert!(
            matches!(a.frame(Some(stop), BOX).1, Some(Request::Load(x)) if x == stop),
            "the redraw after the event asks"
        );
    }

    /// A finished encode is drawn by the next frame (every event redraws), and an encode error
    /// at one size doesn't retry every frame.
    #[test]
    fn an_encoded_image_is_drawn_next_frame() {
        let mut a = art();
        let c = cover(1);
        let e = c.edition;
        a.frame(Some(e), BOX);
        a.loaded(e, Ok(Some(c.clone())));
        let Some(Request::Encode { size, cover, .. }) = a.frame(Some(e), BOX).1 else { panic!("an encode") };
        assert!(a.frame(Some(e), BOX).1.is_none(), "one encode per key");
        a.encoded(e, size, encode(&Picker::halfblocks(), &cover.image, size));
        assert!(matches!(a.frame(Some(e), BOX), (Show::Image(_), None)));
        let small = Size::new(4, 2);
        assert!(matches!(a.frame(Some(e), small).1, Some(Request::Encode { .. })));
        a.encoded(e, small, Err("boom".into()));
        assert!(matches!(a.frame(Some(e), small), (Show::Placeholder, None)), "not retried every frame");
    }

    /// MPRIS asks for the playing cover with art off; a loaded one isn't asked again.
    #[test]
    fn want_works_without_a_picker() {
        let mut a = Art::new(Detection::default());
        let e = ReleaseUid::from_u128(1);
        assert!(matches!(a.want(e), Some(Request::Load(_))));
        a.loaded(e, Ok(Some(cover(1))));
        assert!(a.want(e).is_none());
        assert!(matches!(a.frame(Some(e), BOX), (Show::Placeholder, None)), "nothing drawn with art off");
    }

    fn env(konsole: bool, term: &str) -> Env {
        Env { konsole, term: Some(term.into()), term_program: None }
    }

    /// The owner's Konsole: ratatui-image answers half-blocks (it skips Konsole's sixel), the
    /// terminal reports its cell size; we pick sixel and say why.
    #[test]
    fn konsole_gets_sixel() {
        let blocks = Ok(Answer { protocol: ProtocolType::Halfblocks, cell: Some((9, 19)) });
        let d = decide(Choice::Auto, &blocks, &env(true, "xterm-256color"), None);
        assert_eq!((d.protocol, d.cell, d.reason), (Some(ProtocolType::Sixel), Some((9, 19)), Reason::KonsoleSixel));
        // No cell size anywhere: half-blocks, with that reason.
        let no_cell = Ok(Answer { protocol: ProtocolType::Halfblocks, cell: None });
        assert_eq!(decide(Choice::Auto, &no_cell, &env(true, "xterm-256color"), None).reason, Reason::NoCellSize);
        // The window's pixel size fills in.
        assert_eq!(
            decide(Choice::Auto, &no_cell, &env(true, "xterm-256color"), Some((8, 16))).protocol,
            Some(ProtocolType::Sixel)
        );
    }

    #[test]
    fn foot_answers_and_term_hints_cover_a_silent_query() {
        let answered = Ok(Answer { protocol: ProtocolType::Sixel, cell: Some((10, 21)) });
        assert_eq!(
            decide(Choice::Auto, &answered, &env(false, "foot"), None).reason,
            Reason::Answered(ProtocolType::Sixel)
        );
        let silent = Err("no response".to_owned());
        let d = decide(Choice::Auto, &silent, &env(false, "foot-extra"), Some((10, 21)));
        assert_eq!((d.protocol, d.reason), (Some(ProtocolType::Sixel), Reason::TermHint("TERM=foot-extra".into())));
        // An unknown terminal that doesn't answer: half-blocks, and the error is kept.
        let d = decide(Choice::Auto, &silent, &env(false, "xterm-256color"), Some((10, 21)));
        assert_eq!(d.reason, Reason::NoAnswer("no response".into()));
        let plain = Ok(Answer { protocol: ProtocolType::Halfblocks, cell: Some((10, 21)) });
        assert_eq!(decide(Choice::Auto, &plain, &env(false, "linux"), None).reason, Reason::NoGraphics);
    }

    #[test]
    fn tui_toml_wins_and_only_auto_fallbacks_are_announced() {
        let blocks = Ok(Answer { protocol: ProtocolType::Halfblocks, cell: None });
        let d = decide(Choice::Sixel, &blocks, &env(false, "linux"), None);
        assert_eq!((d.protocol, d.reason), (Some(ProtocolType::Sixel), Reason::Configured(ProtocolType::Sixel)));
        assert_eq!(decide(Choice::Off, &blocks, &Env::default(), None).protocol, None);
        let auto = Detection { picker: Some(Picker::halfblocks()), reason: Reason::NoGraphics };
        let notice = auto.fallback_notice().unwrap();
        assert!(
            notice.contains("half-blocks") && notice.contains("no sixel") && notice.contains("art = \"sixel\""),
            "{notice}"
        );
        assert!(Detection::fixed(Picker::halfblocks()).fallback_notice().is_none(), "asked for: no notice");
    }
}
