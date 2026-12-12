//! The extractor sidecar as the hand-run tools start it.

use std::path::Path;

use chorus_providers::extract::launch::{Launch, Sandbox};

use super::args::Res;

/// A launch of the sidecar from the environment `env` and the source `source` (both made
/// absolute), with yt-dlp's cache in `cache`.
pub fn launch(env: &Path, source: &Path, cache: &Path) -> Res<Launch> {
    let env = std::fs::canonicalize(env).map_err(|e| format!("the environment {}: {e}", env.display()))?;
    let source = std::fs::canonicalize(source).map_err(|e| format!("the source {}: {e}", source.display()))?;
    Ok(Launch::for_env(&env, &source, cache, Sandbox::detect()))
}
