//! OpenAPI schemas for domain types that appear on the native API (feature `openapi`).
//!
//! Most wire types derive `utoipa::ToSchema` next to their serde derives (`cfg_attr`), so the
//! schema and the JSON can't drift apart. Two kinds need a hand-written impl here:
//!
//! * [`Id<T>`]: generic over an uninhabited marker. Each kind becomes its own *named* integer
//!   schema (`TrackId`, `ArtistId`…, from [`Entity::NAME`]), so a generated client sees distinct
//!   types and can brand them; an anonymous `integer` everywhere would throw that away.
//! * [`Uid<T>`]: the same for public ids, as named uuid strings (`TrackUid`…).
//! * [`wire_enum!`](crate::wire_enum) enums: their serde impls are hand-written by the macro, so
//!   the schema is built from the same `ALL` / `as_str` the macro generates. The macro itself
//!   can't emit it: it is also expanded in crates without this feature.

use std::borrow::Cow;

use utoipa::openapi::schema::{KnownFormat, ObjectBuilder, SchemaFormat, SchemaType, Type};
use utoipa::openapi::{RefOr, Schema};
use utoipa::{PartialSchema, ToSchema};

use crate::entity::Entity;
use crate::id::{Id, Uid};

impl<T: Entity> PartialSchema for Id<T> {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::Integer))
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Int64)))
            .description(Some(format!("A {} id (chorus's own; not interchangeable with other kinds).", T::NAME)))
            .into()
    }
}

impl<T: Entity> ToSchema for Id<T> {
    fn name() -> Cow<'static, str> {
        Cow::Owned(format!("{}Id", T::NAME))
    }
}

impl<T: Entity> PartialSchema for Uid<T> {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::String))
            .format(Some(SchemaFormat::Custom("uuid".into())))
            .description(Some(format!(
                "A {}'s public id (a uuid; a merged-away one answers 308 with the survivor).",
                T::NAME
            )))
            .into()
    }
}

impl<T: Entity> ToSchema for Uid<T> {
    fn name() -> Cow<'static, str> {
        Cow::Owned(format!("{}Uid", T::NAME))
    }
}

/// A string enum schema from a `wire_enum!` type's `ALL` and `as_str`.
macro_rules! wire_enum_schema {
    ($($t:path),+ $(,)?) => {$(
        impl PartialSchema for $t {
            fn schema() -> RefOr<Schema> {
                ObjectBuilder::new()
                    .schema_type(SchemaType::Type(Type::String))
                    .enum_values(Some(<$t>::ALL.iter().map(|v| v.as_str())))
                    .into()
            }
        }
        impl ToSchema for $t {}
    )+};
}

wire_enum_schema!(
    crate::change::SumKind,
    crate::skip::SkipKind,
    crate::stream::ProviderId,
    crate::stream::RemoteKind,
    crate::stream::TrackKind,
    crate::stream::UpdateStage,
    crate::stream::WarningClass,
    crate::queue::Repeat,
    crate::settings::WhoseSongs,
    crate::review::Reviewer,
    crate::audio::Codec,
    crate::quality::Quality,
    crate::device::DeviceKind,
    crate::user::Standing,
    crate::scope::Scope,
    crate::login::AuthMode,
    crate::login::LoginMethod,
    crate::listen::EndReason,
    crate::listen::ImportSource,
    crate::listen::ImportFormat,
    crate::listen::OriginKind,
    crate::link::LinkMethod,
    crate::link::StreamLookup,
    crate::link::TextState,
    crate::source::Source,
    crate::tags::TagField,
    crate::library_op::OpKind,
    crate::library_op::OpState,
    crate::library_op::ItemState,
    crate::genre::TagSource,
    crate::matching::MatchQuality,
    crate::like::Feeling,
    crate::outbox::Sink,
    crate::outbox::AccountState,
    crate::settings::ServerSettingKey,
    crate::settings::SettingLock,
    crate::download::DownloadFormat,
    crate::outbox::DeliveryState,
    crate::outbox::FailureClass,
    crate::playlist::Access,
    crate::playlist::FolderContents,
    crate::playlist::Role,
    crate::playlist::Resolution,
    crate::playlist::PlaylistKind,
    crate::rating::ExclusionScope,
    crate::radio::Known,
    crate::radio::RadioFrom,
    crate::rating::TargetKind,
    crate::rating::StarKind,
    crate::credit::AliasKind,
    crate::credit::AliasSource,
    crate::release::PrimaryType,
    crate::release::SecondaryType,
    crate::release::ReleaseStatus,
    crate::release::MediumFormat,
    crate::title::RecordingVersion,
    crate::stream_match::Kin,
    crate::asset::CopyKind,
    crate::asset::CopyMedia,
    crate::asset::CopyStatus,
    crate::asset::Provenance,
    crate::asset::Service,
    crate::lyrics::LyricsKind,
    crate::lyrics::LyricsSource,
    crate::copy_rule::Network,
    crate::copy_rule::RuleLevel,
    crate::catalog::ArtistKind,
    crate::catalog::ArtistRelationKind,
    crate::catalog::SongTie,
    crate::catalog::FactSource,
    crate::catalog::CreditRole,
    crate::catalog::DefaultReason,
    crate::curation::ReviewKind,
    crate::curation::ReviewState,
    crate::curation::Verdict,
    crate::curation::ReviewOutcome,
    crate::curation::EventKind,
    crate::curation::ActorKind,
    crate::curation::LibraryEntity,
    crate::curation::ScanStage,
);

impl PartialSchema for crate::rating::Stars {
    fn schema() -> RefOr<Schema> {
        ObjectBuilder::new()
            .schema_type(SchemaType::Type(Type::Integer))
            .minimum(Some(1))
            .maximum(Some(crate::rating::Stars::MAX))
            .description(Some("A rating, 1 to 5 stars (no rating is the absence of one, never 0)."))
            .into()
    }
}

impl ToSchema for crate::rating::Stars {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::Track;
    use crate::queue::Repeat;

    #[test]
    fn ids_are_named_per_kind_and_wire_enums_list_their_wire_names() {
        assert_eq!(<Id<Track> as ToSchema>::name(), "TrackId");
        let json = serde_json::to_value(<Repeat as PartialSchema>::schema()).unwrap_or_default();
        assert_eq!(json["enum"], serde_json::json!(["off", "all", "one"]));
    }
}
