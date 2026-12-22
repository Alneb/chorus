//! Where an album's title came from, and what that makes of the names around it.

use chorus_domain::credit::AliasSource;

/// Where [`TagFacts::album`](crate::TagFacts::album) came from. A guessed title is stored with the source `inferred`,
/// and the identify stage may move such a file into its folder's tagged album (with a review
/// item to confirm; the owner's "inherit + review", decisions_owner.md).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AlbumFrom {
    #[default]
    Tags,
    /// No album tag: the folder's name (or the title, for a file at the root).
    Path,
    /// A stream provider's row, not a file (`remote.rs`): every name in the facts is its.
    Provider,
}

impl AlbumFrom {
    pub const fn alias_source(self) -> AliasSource {
        match self {
            Self::Tags => AliasSource::FileTag,
            Self::Path => AliasSource::Inferred,
            Self::Provider => AliasSource::Provider,
        }
    }

    /// The source of the other names (artists, titles): only an album is ever guessed.
    pub(crate) const fn name_source(self) -> AliasSource {
        match self {
            Self::Tags | Self::Path => AliasSource::FileTag,
            Self::Provider => AliasSource::Provider,
        }
    }
}
