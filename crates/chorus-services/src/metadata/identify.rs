//! "Which recording is this?", asked by its sound [G-017] (docs/design/FINGERPRINTS.md). One song at
//! a time: when a person asks and, only where the owner chose it, for files without tags (`super::untagged`).

use std::sync::Arc;

use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_metadata::hearing::{AudioLookup, AudioPrint, Heard};
use chorus_metadata::model::Source;

use super::{Answer, Metadata, MetadataError};
use crate::hearing::Ears;

/// Any [`AudioLookup`], object-safe.
pub trait AnyAudioLookup: Send + Sync {
    fn name(&self) -> Source;
    fn ask<'a>(&'a self, print: &'a AudioPrint) -> Answer<'a, Vec<Heard>>;
}

impl<S: AudioLookup> AnyAudioLookup for S {
    fn name(&self) -> Source {
        self.source()
    }
    fn ask<'a>(&'a self, print: &'a AudioPrint) -> Answer<'a, Vec<Heard>> {
        Box::pin(self.identify(print))
    }
}

/// What reads the sound, and who knows it.
#[derive(Clone)]
pub(super) struct Identifier {
    ears: Ears,
    lookup: Arc<dyn AnyAudioLookup>,
}

impl Identifier {
    pub(super) fn name(&self) -> Source {
        self.lookup.name()
    }
}

impl Metadata {
    /// Identify songs by their sound with `lookup`. Without a fingerprinter nothing can be asked.
    #[must_use]
    pub fn with_identifier(mut self, ears: Ears, lookup: Arc<dyn AnyAudioLookup>) -> Self {
        self.identifier = ears.fingerprints().then_some(Identifier { ears, lookup });
        self
    }

    /// The recordings that sound like this one, best first. Nothing is linked.
    pub async fn identify(&self, recording: Id<Recording>, source: Source) -> Result<Vec<Heard>, MetadataError> {
        let with = self.identifier.as_ref().filter(|i| i.name() == source).ok_or(MetadataError::Off(source))?;
        let sound = self.store.sound_of(recording).await?.ok_or(MetadataError::NotFound("file"))?;
        let print = with.ears.print(&sound).await?;
        Ok(with.lookup.ask(&print).await?)
    }
}
