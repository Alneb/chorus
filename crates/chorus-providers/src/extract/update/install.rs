//! Making a new environment (DISCOVERY.md §5 step 3): a venv, the pinned dependencies with
//! their hashes, then the three verified wheels with `--no-deps`. Behind a trait so the tests
//! can make fake environments without uv or the network.

use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use tracing::info;

use crate::stream::BoxFuture;

/// Builds an environment at `env` from downloaded, already verified wheels.
pub trait Installer: Send + Sync + Debug {
    fn install<'a>(&'a self, env: &'a Path, wheels: &'a [PathBuf]) -> BoxFuture<'a, Result<(), String>>;
}

/// The real installer: [uv](https://github.com/astral-sh/uv).
#[derive(Debug, Clone)]
pub struct Uv {
    pub uv: PathBuf,
    /// The base interpreter for the new venv (the running environment's, resolved).
    pub python: PathBuf,
    /// The dependencies' pins with hashes (`extract/requirements-deps.txt`, exported from the
    /// lockfile without the three updated packages).
    pub requirements: PathBuf,
    /// uv's download cache.
    pub cache: PathBuf,
}

impl Uv {
    async fn run(&self, what: &str, args: &[&std::ffi::OsStr]) -> Result<(), String> {
        info!(stage = "install", step = what, "running uv");
        let out = tokio::process::Command::new(&self.uv)
            .args(args)
            .env("UV_CACHE_DIR", &self.cache)
            .env("UV_NO_CONFIG", "1")
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|e| format!("{what}: {}: {e}", self.uv.display()))?;
        if out.status.success() {
            return Ok(());
        }
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(6).collect();
        Err(format!("{what} failed ({}): {}", out.status, tail.into_iter().rev().collect::<Vec<_>>().join(" | ")))
    }
}

impl Installer for Uv {
    fn install<'a>(&'a self, env: &'a Path, wheels: &'a [PathBuf]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let py = env.join("bin").join("python");
            self.run("venv", &["venv".as_ref(), "--python".as_ref(), self.python.as_os_str(), env.as_os_str()]).await?;
            self.run(
                "dependencies",
                &[
                    "pip".as_ref(),
                    "install".as_ref(),
                    "--python".as_ref(),
                    py.as_os_str(),
                    "--no-deps".as_ref(),
                    "--require-hashes".as_ref(),
                    "-r".as_ref(),
                    self.requirements.as_os_str(),
                ],
            )
            .await?;
            let mut args: Vec<&std::ffi::OsStr> =
                vec!["pip".as_ref(), "install".as_ref(), "--python".as_ref(), py.as_os_str(), "--no-deps".as_ref()];
            args.extend(wheels.iter().map(|w| w.as_os_str()));
            self.run("packages", &args).await
        })
    }
}
