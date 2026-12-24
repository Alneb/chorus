//! A track being decoded into the ring, and how one becomes the next without a seam.

use chorus_domain::time::Position;

use crate::audio::LoadId;
use crate::audio::convert::{Conformer, ConvertError, JOIN_FRAMES};
use crate::audio::decode::{DecodeError, Spec, TrackDecoder};

pub(super) struct Track {
    pub load: LoadId,
    pub decoder: TrackDecoder,
    conformer: Conformer,
    /// Fully decoded (its end is marked); kept so a seek back into its tail still works.
    pub done: bool,
    /// Its beginning, decoded already while the one before it ended.
    head: Vec<f32>,
    /// Nothing comes after `head`.
    over: bool,
}

/// What [`Track::next`] gives, as the output takes it.
pub(super) enum Block {
    Sound(Vec<f32>),
    /// The track's last, and what the next one begins with: not empty only where both went through one resampler.
    Last(Vec<f32>, Vec<f32>),
}

impl Track {
    pub fn new(load: LoadId, decoder: TrackDecoder, to: Spec) -> Result<Self, DecodeError> {
        let conformer = conformer_for(&decoder, to)?;
        Ok(Self { load, decoder, conformer, done: false, head: Vec::new(), over: false })
    }

    /// Go on at `to`.
    pub fn seek(&mut self, to: Position) -> Result<(), DecodeError> {
        self.decoder.seek(to)?;
        self.conformer = conformer_for(&self.decoder, self.conformer.to())?;
        self.head.clear();
        (self.done, self.over) = (false, false);
        Ok(())
    }

    /// The next of it. Where it ends, `next` follows without a gap if it is here.
    pub fn next(&mut self, next: Option<&mut Self>) -> Result<Block, DecodeError> {
        let broken = |e: ConvertError| DecodeError::Decode(e.to_string());
        if !self.head.is_empty() {
            let head = std::mem::take(&mut self.head);
            return Ok(Block::Sound(self.conformer.push(&head).map_err(broken)?.to_vec()));
        }
        if !self.over
            && let Some(block) = self.decoder.next_block()?
        {
            return Ok(Block::Sound(self.conformer.push(block).map_err(broken)?.to_vec()));
        }
        if let Some(next) = next
            && self.conformer.goes_on_as(&next.conformer)
            && next.read_head()
        {
            // One resampler runs on over the seam: to it both are one piece of music.
            let (last, first) = self.conformer.join(&std::mem::take(&mut next.head)).map_err(broken)?;
            std::mem::swap(&mut self.conformer, &mut next.conformer);
            return Ok(Block::Last(last, first));
        }
        Ok(Block::Last(self.conformer.finish().map_err(broken)?.to_vec(), Vec::new()))
    }

    /// Decode as much of the beginning as the end of the one before needs. `false`: it is shorter than that, or
    /// doesn't come; what there is stays for its own turn, and so does what is wrong with it.
    fn read_head(&mut self) -> bool {
        let enough = JOIN_FRAMES * self.decoder.spec().channels;
        while self.head.len() < enough && !self.over {
            match self.decoder.next_block() {
                Ok(Some(block)) => self.head.extend_from_slice(block),
                Ok(None) => self.over = true,
                Err(_) => return false,
            }
        }
        self.head.len() >= enough
    }
}

fn conformer_for(d: &TrackDecoder, to: Spec) -> Result<Conformer, DecodeError> {
    Conformer::new(d.spec(), to).map_err(|e| DecodeError::Unsupported(e.to_string()))
}
