//! Covers on the terminal (TUI.md §Cover art): which protocol (ratatui-image's detection, or
//! `tui.toml`'s `art`), the decoded covers and their encoded forms, and what the cover column
//! draws this frame. Fetching, caching on disk and the accent are client-core's (`cover`,
//! `accent`); this is only the terminal side.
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

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chorus_client_core::cover::Cover;
use chorus_domain::id::ReleaseUid;
use image::DynamicImage;
use ratatui::layout::Size;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use ratatui_image::{FilterType, Resize};

use crate::config;

/// Decoded covers kept in memory.
const KEEP_DECODED: usize = 24;
/// Encoded images kept (a few sizes of the last few covers).
const KEEP_ENCODED: usize = 8;
/// A cover that failed to load (offline) is asked again after this.
const RETRY_AFTER: Duration = Duration::from_secs(30);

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

#[derive(Default)]
pub struct Art {
    picker: Option<Picker>,
    decoded: Vec<Arc<Cover>>,
    missing: HashSet<ReleaseUid>,
    failed: HashMap<ReleaseUid, Instant>,
    loading: HashSet<ReleaseUid>,
    encoded: Vec<((ReleaseUid, Size), Arc<Protocol>)>,
    encoding: HashSet<(ReleaseUid, Size)>,
    last: Option<((ReleaseUid, Size), Arc<Protocol>)>,
}

// ratatui-image's `Protocol` has no `Debug`.
impl std::fmt::Debug for Show {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Image(p) => write!(f, "Image({:?})", p.size()),
            Self::Placeholder => f.write_str("Placeholder"),
        }
    }
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Load(e) => write!(f, "Load({e})"),
            Self::Encode { edition, size, .. } => write!(f, "Encode({edition}, {size:?})"),
        }
    }
}

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Art")
            .field("protocol", &self.protocol())
            .field("decoded", &self.decoded.len())
            .field("encoded", &self.encoded.len())
            .finish_non_exhaustive()
    }
}

/// Pick the protocol before the terminal enters raw mode and before anything reads stdin
/// (ratatui-image asks the terminal with escape sequences and reads its answer).
pub fn detect(art: config::Art) -> Option<Picker> {
    let forced = match art {
        config::Art::Off => return None,
        config::Art::Halfblocks => return Some(Picker::halfblocks()),
        config::Art::Auto => None,
        config::Art::Sixel => Some(ProtocolType::Sixel),
        config::Art::Kitty => Some(ProtocolType::Kitty),
        config::Art::Iterm2 => Some(ProtocolType::Iterm2),
    };
    let mut picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks());
    if let Some(p) = forced {
        picker.set_protocol_type(p);
    }
    Some(picker)
}

pub const fn protocol_name(p: ProtocolType) -> &'static str {
    match p {
        ProtocolType::Halfblocks => "half-blocks",
        ProtocolType::Sixel => "sixel",
        ProtocolType::Kitty => "kitty",
        ProtocolType::Iterm2 => "iTerm2",
    }
}

impl Art {
    pub fn new(picker: Option<Picker>) -> Self {
        Self { picker, ..Self::default() }
    }

    /// "sixel", "half-blocks", "off".
    pub fn protocol(&self) -> &'static str {
        self.picker.as_ref().map_or("off", |p| protocol_name(p.protocol_type()))
    }

    pub const fn enabled(&self) -> bool {
        self.picker.is_some()
    }

    /// The decoded cover of `edition`, if loaded.
    pub fn cover(&self, edition: ReleaseUid) -> Option<&Arc<Cover>> {
        self.decoded.iter().find(|c| c.edition == edition)
    }

    /// What to draw for `edition` in a box of `size` cells, and the work that would make it
    /// drawable (to run now).
    pub fn frame(&mut self, edition: Option<ReleaseUid>, size: Size) -> (Show, Option<Request>) {
        let Some(edition) = edition.filter(|_| self.picker.is_some() && size.width > 1 && size.height > 1) else {
            return (Show::Placeholder, None);
        };
        let key = (edition, size);
        if let Some((_, p)) = self.encoded.iter().find(|(k, _)| *k == key) {
            let p = p.clone();
            self.last = Some((key, p.clone()));
            return (Show::Image(p), None);
        }
        let request = match self.cover(edition).cloned() {
            Some(cover) if self.encoding.insert(key) => Some(Request::Encode { edition, size, cover }),
            None if self.missing.contains(&edition) => return (Show::Placeholder, None),
            None if self.failed.get(&edition).is_none_or(|t| t.elapsed() >= RETRY_AFTER) && self.loading.insert(edition) => {
                Some(Request::Load(edition))
            }
            // Already encoding/loading, or a recent failure is still cooling down.
            Some(_) | None => None,
        };
        // Guard 3: keep the last image while loading only at the same size.
        let keep = self.last.as_ref().filter(|((_, s), _)| *s == size).map(|(_, p)| Show::Image(p.clone()));
        (keep.unwrap_or(Show::Placeholder), request)
    }

    /// A load finished.
    pub fn loaded(&mut self, edition: ReleaseUid, result: Result<Option<Arc<Cover>>, String>) {
        self.loading.remove(&edition);
        match result {
            Ok(Some(c)) => {
                self.decoded.retain(|d| d.edition != edition);
                self.decoded.push(c);
                if self.decoded.len() > KEEP_DECODED {
                    self.decoded.remove(0);
                }
            }
            Ok(None) => drop(self.missing.insert(edition)),
            Err(e) => {
                tracing::debug!(%edition, error = %e, "cover not loaded");
                self.failed.insert(edition, Instant::now());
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
                tracing::warn!(%edition, error = %e, "cover not encoded");
                self.missing.insert(edition);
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

/// Square-crop (covers fill the same box), scale to the box, encode.
pub fn encode(picker: &Picker, image: &DynamicImage, size: Size) -> Result<Protocol, String> {
    let (wide, tall) = (image.width(), image.height());
    let edge = wide.min(tall);
    let square = image.crop_imm((wide - edge) / 2, (tall - edge) / 2, edge, edge);
    picker.new_protocol(square, size, Resize::Scale(Some(FilterType::Triangle))).map_err(|e| e.to_string())
}
