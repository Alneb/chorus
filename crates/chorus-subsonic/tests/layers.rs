//! The adapters reach the store only through chorus-services: the same check as chorus-api's
//! (one file, so the rule has one definition), run with this crate's tests too.

#[path = "../../chorus-api/tests/layers.rs"]
mod layers;
