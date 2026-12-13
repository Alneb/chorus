//! All of chorus-domain's integration tests, in ONE test binary (docs/REFACTOR-build-setup.md).
//! Run one file's tests with `cargo test -p chorus-domain --test it <module>::`.
//!
//! The modules are `#[cfg(test)]` so clippy's `allow-expect-in-tests` covers their helpers too
//! (a broken fixture should fail loudly), without a crate-wide `allow`.

#[cfg(test)]
mod catalogue_link_cases;
#[cfg(test)]
mod name_key_fixture;
