//! All of chorus-metadata's integration tests, in ONE test binary (docs/REFACTOR-build-setup.md).
//! Run one file's tests with `cargo test -p chorus-metadata --test it <module>::`.
//!
//! The modules are `#[cfg(test)]` so clippy's `allow-expect-in-tests` covers their helpers too.

#[cfg(test)]
mod catalogue_cases;
#[cfg(test)]
mod layers;
#[cfg(test)]
mod normal_forms;
