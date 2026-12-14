//! How the sidecar process is started: which Python, which code, which sandbox.
//!
//! The command line is built by one pure function ([`Launch::command_line`]) so the sandbox's
//! rules are visible and tested as data (DISCOVERY.md §2):
//! * no access to the library, the database, `server.key` or the user's home: bwrap shows the
//!   process only `/usr`, `/etc`, the environment, the sidecar's code and its cache directory;
//! * one writable directory, the cache;
//! * network on;
//! * a memory cap: `MemoryMax` under systemd-run, and the supervisor's RSS watch under every
//!   sandbox (`supervisor::rss_of_tree`), so the cap holds even with no sandbox at all.
//!
//! Sandbox choice, in order: bwrap when it is installed and works (the container image ships it,
//! but inside a container it can't mount `/proc`, so it is tried once first), else
//! `systemd-run --user --scope` (memory cap only: a scope can't hide files), else none, with a
//! loud warning at every start.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The sandbox the sidecar runs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sandbox {
    /// bubblewrap: a private mount namespace showing only what the sidecar needs.
    Bwrap(PathBuf),
    /// A transient systemd scope with `MemoryMax`: no filesystem isolation.
    SystemdRun(PathBuf),
    /// Nothing: the sidecar runs as chorusd's user, with its view of the disk.
    None,
}

impl Sandbox {
    /// The best sandbox this machine has, found by looking for the programs on `PATH` (plus the
    /// usual `/usr/bin`). `CHORUS_EXTRACT_SANDBOX=none|bwrap|systemd-run` forces one.
    pub fn detect() -> Self {
        let forced = std::env::var("CHORUS_EXTRACT_SANDBOX").ok();
        let find = |name: &str| which(name);
        match forced.as_deref() {
            Some("none") => return Self::None,
            Some("bwrap") => return find("bwrap").map_or(Self::None, Self::Bwrap),
            Some("systemd-run") => return find("systemd-run").map_or(Self::None, Self::SystemdRun),
            _ => {}
        }
        if let Some(p) = find("bwrap").filter(|p| bwrap_works(p)) {
            Self::Bwrap(p)
        } else if let Some(p) = find("systemd-run") {
            Self::SystemdRun(p)
        } else {
            Self::None
        }
    }

    pub const fn label(&self) -> &'static str {
        match self {
            Self::Bwrap(_) => "bwrap",
            Self::SystemdRun(_) => "systemd-run",
            Self::None => "none",
        }
    }
}

/// Whether bwrap can build the sidecar's namespaces here. Inside a container it usually can't
/// (podman and Docker mask parts of `/proc`, so a fresh `/proc` mount is refused), and every
/// sidecar start would fail; the container is then the sandbox.
fn bwrap_works(bwrap: &Path) -> bool {
    let tried = std::process::Command::new(bwrap)
        .args(["--unshare-all", "--share-net", "--ro-bind", "/", "/", "--proc", "/proc", "--dev", "/dev", "true"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .output();
    match tried {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            let why = String::from_utf8_lossy(&out.stderr);
            tracing::warn!(why = why.trim(), "bwrap is installed but can't sandbox here; trying the next sandbox");
            false
        }
        Err(e) => {
            tracing::warn!(error = %e, "bwrap is installed but didn't start; trying the next sandbox");
            false
        }
    }
}

/// A program on `PATH` (or in `/usr/bin`), if it exists.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).chain([PathBuf::from("/usr/bin")]).map(|d| d.join(name)).find(|p| p.is_file())
}

/// Everything needed to start one sidecar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The environment's interpreter (`<env>/bin/python`).
    pub python: PathBuf,
    /// The environment's root (a venv): shown read-only.
    pub env_dir: PathBuf,
    /// The base interpreter's prefix when it lives outside `/usr` (a uv-managed Python under a
    /// home directory): shown read-only, and nothing else of that home.
    pub python_home: Option<PathBuf>,
    /// The directory holding the `chorus_extract` package (`extract/src` in the repository):
    /// shown read-only and put on `PYTHONPATH`. Kept apart from the environment so an update
    /// swaps third-party packages only.
    pub source: PathBuf,
    /// The one writable directory (yt-dlp's cache, the JS runtime's cache).
    pub cache_dir: PathBuf,
    /// JS runtimes for yt-dlp's challenges, in preference order (`deno,quickjs`).
    pub js: String,
    pub sandbox: Sandbox,
    /// Memory cap in bytes (512 MB by default).
    pub memory_cap: u64,
    /// Worker threads in the sidecar.
    pub workers: u8,
}

pub const DEFAULT_MEMORY_CAP: u64 = 1536 * 1024 * 1024;
pub const DEFAULT_JS: &str = "deno,quickjs";

impl Launch {
    /// A launch for the environment at `env_dir`, reading its `pyvenv.cfg` to find where the
    /// base interpreter lives.
    pub fn for_env(env_dir: &Path, source: &Path, cache_dir: &Path, sandbox: Sandbox) -> Self {
        Self {
            python: env_dir.join("bin").join("python"),
            env_dir: env_dir.to_owned(),
            python_home: python_home(env_dir),
            source: source.to_owned(),
            cache_dir: cache_dir.to_owned(),
            js: DEFAULT_JS.to_owned(),
            sandbox,
            memory_cap: DEFAULT_MEMORY_CAP,
            workers: 4,
        }
    }

    /// The environment variables the sidecar gets (and nothing else: bwrap clears the rest).
    fn env(&self) -> Vec<(&'static str, OsString)> {
        let cache = self.cache_dir.as_os_str().to_owned();
        let sub = |s: &str| self.cache_dir.join(s).into_os_string();
        vec![
            ("PATH", "/usr/local/bin:/usr/bin:/bin".into()),
            ("HOME", cache.clone()),
            ("PYTHONPATH", self.source.as_os_str().to_owned()),
            ("PYTHONDONTWRITEBYTECODE", "1".into()),
            ("PYTHONUNBUFFERED", "1".into()),
            ("CHORUS_EXTRACT_CACHE", cache),
            ("CHORUS_EXTRACT_JS", self.js.clone().into()),
            ("CHORUS_EXTRACT_WORKERS", self.workers.to_string().into()),
            ("XDG_CACHE_HOME", sub("xdg")),
            ("DENO_DIR", sub("deno")),
            ("LANG", "C.UTF-8".into()),
        ]
    }

    /// The program and its arguments, sandbox included. Pure: the tests read it as data.
    pub fn command_line(&self) -> (PathBuf, Vec<OsString>) {
        // `-s`: no user site-packages; `-m`: the package from PYTHONPATH.
        let python_args: Vec<OsString> =
            vec![self.python.clone().into_os_string(), "-s".into(), "-m".into(), "chorus_extract".into()];
        match &self.sandbox {
            Sandbox::Bwrap(bwrap) => {
                let mut a: Vec<OsString> = Vec::new();
                let mut push = |xs: &[&std::ffi::OsStr]| a.extend(xs.iter().map(|x| (*x).to_owned()));
                push(&["--die-with-parent".as_ref(), "--new-session".as_ref()]);
                push(&["--unshare-all".as_ref(), "--share-net".as_ref()]);
                push(&["--ro-bind".as_ref(), "/usr".as_ref(), "/usr".as_ref()]);
                // Merged-/usr systems link these into /usr; older ones have real directories.
                for dir in ["/bin", "/sbin", "/lib", "/lib64", "/lib32"] {
                    let p = Path::new(dir);
                    if let Ok(target) = std::fs::read_link(p) {
                        push(&["--symlink".as_ref(), target.as_os_str(), dir.as_ref()]);
                    } else if p.is_dir() {
                        push(&["--ro-bind".as_ref(), dir.as_ref(), dir.as_ref()]);
                    }
                }
                // /etc: DNS, TLS roots, nsswitch. Nothing of chorus's lives there.
                push(&["--ro-bind".as_ref(), "/etc".as_ref(), "/etc".as_ref()]);
                push(&["--proc".as_ref(), "/proc".as_ref(), "--dev".as_ref(), "/dev".as_ref()]);
                push(&["--tmpfs".as_ref(), "/tmp".as_ref()]);
                for ro in [Some(&self.env_dir), self.python_home.as_ref(), Some(&self.source)].into_iter().flatten() {
                    if !ro.starts_with("/usr") {
                        push(&["--ro-bind".as_ref(), ro.as_os_str(), ro.as_os_str()]);
                    }
                }
                push(&["--bind".as_ref(), self.cache_dir.as_os_str(), self.cache_dir.as_os_str()]);
                push(&["--chdir".as_ref(), self.cache_dir.as_os_str()]);
                push(&["--clearenv".as_ref()]);
                for (k, v) in self.env() {
                    push(&["--setenv".as_ref(), k.as_ref(), v.as_os_str()]);
                }
                a.push("--".into());
                a.extend(python_args);
                (bwrap.clone(), a)
            }
            Sandbox::SystemdRun(run) => {
                let mut a: Vec<OsString> = ["--user", "--scope", "--quiet", "--collect"].map(Into::into).to_vec();
                a.push(format!("--property=MemoryMax={}", self.memory_cap).into());
                a.push("--property=MemorySwapMax=0".into());
                a.push("--".into());
                a.extend(python_args);
                (run.clone(), a)
            }
            Sandbox::None => {
                let mut it = python_args.into_iter();
                let program = it.next().map(PathBuf::from).unwrap_or_default();
                (program, it.collect())
            }
        }
    }

    /// The environment to set on the spawned command (bwrap passes its own `--setenv`s; the
    /// others get these on a cleared environment).
    pub fn command_env(&self) -> Vec<(&'static str, OsString)> {
        match self.sandbox {
            Sandbox::Bwrap(_) => Vec::new(),
            Sandbox::SystemdRun(_) | Sandbox::None => {
                let mut env = self.env();
                // systemd-run --user needs the session bus to reach the user manager.
                for keep in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
                    if let Some(v) = std::env::var_os(keep) {
                        env.push((keep, v));
                    }
                }
                env
            }
        }
    }
}

/// The base interpreter's prefix, from `<env>/pyvenv.cfg`'s `home = <prefix>/bin`, when it is
/// outside `/usr` (otherwise `/usr` is already shown).
pub fn python_home(env_dir: &Path) -> Option<PathBuf> {
    let cfg = std::fs::read_to_string(env_dir.join("pyvenv.cfg")).ok()?;
    let home = cfg.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == "home").then(|| PathBuf::from(v.trim()))
    })?;
    let prefix = if home.ends_with("bin") { home.parent()?.to_owned() } else { home };
    (!prefix.starts_with("/usr")).then_some(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(sandbox: Sandbox) -> Launch {
        Launch {
            python: "/data/extract/envs/a/bin/python".into(),
            env_dir: "/data/extract/envs/a".into(),
            python_home: Some("/opt/python3.13".into()),
            source: "/opt/chorus/extract/src".into(),
            cache_dir: "/data/extract/cache".into(),
            js: DEFAULT_JS.into(),
            sandbox,
            memory_cap: DEFAULT_MEMORY_CAP,
            workers: 4,
        }
    }

    fn args(l: &Launch) -> Vec<String> {
        l.command_line().1.into_iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn bwrap_shows_only_the_env_the_code_and_a_writable_cache() {
        let l = launch(Sandbox::Bwrap("/usr/bin/bwrap".into()));
        let a = args(&l);
        let joined = a.join(" ");
        assert!(joined.contains("--unshare-all --share-net"));
        assert!(joined.contains("--ro-bind /data/extract/envs/a /data/extract/envs/a"));
        assert!(joined.contains("--ro-bind /opt/python3.13 /opt/python3.13"));
        assert!(joined.contains("--ro-bind /opt/chorus/extract/src /opt/chorus/extract/src"));
        assert!(joined.contains("--bind /data/extract/cache /data/extract/cache"));
        assert!(joined.contains("--clearenv"));
        assert!(joined.ends_with("-- /data/extract/envs/a/bin/python -s -m chorus_extract"));
        // The only writable bind is the cache; no home, no database, no library.
        let writable: Vec<_> = a.windows(2).filter(|w| w[0] == "--bind").map(|w| w[1].clone()).collect();
        assert_eq!(writable, ["/data/extract/cache"]);
        assert!(!joined.contains("/home"));
    }

    #[test]
    fn systemd_run_caps_memory_and_no_sandbox_runs_python_directly() {
        let l = launch(Sandbox::SystemdRun("/usr/bin/systemd-run".into()));
        let a = args(&l);
        assert!(a.contains(&format!("--property=MemoryMax={DEFAULT_MEMORY_CAP}")));
        assert!(a.contains(&"--scope".to_owned()));
        let l = launch(Sandbox::None);
        let (program, a) = l.command_line();
        assert_eq!(program, PathBuf::from("/data/extract/envs/a/bin/python"));
        assert_eq!(a, ["-s", "-m", "chorus_extract"].map(OsString::from));
        assert!(l.command_env().iter().any(|(k, v)| *k == "PYTHONPATH" && v == "/opt/chorus/extract/src"));
    }

    #[test]
    fn python_home_comes_from_pyvenv_cfg() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pyvenv.cfg"), "home = /opt/py/cpython-3.13/bin\nversion = 3.13\n").unwrap();
        assert_eq!(python_home(dir.path()), Some(PathBuf::from("/opt/py/cpython-3.13")));
        std::fs::write(dir.path().join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
        assert_eq!(python_home(dir.path()), None);
    }
}
