//! `chorusd.toml`: any of chorusd's flags, written down (`--listen` is `listen = "…"`).
//!
//! The file has no list of settings of its own: each key is a flag's name, of `chorusd` or of any of its commands,
//! and becomes that flag's default. So a flag wins over its environment variable, that over the file, and the file
//! over what is built in; a value is checked as if it had been typed.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::{Arg, ArgAction, Command};

/// Read when it is there and no other was named, beside the default database.
const USUAL: &str = "chorusd.toml";
const FLAG: &str = "--config";

/// `cmd` with the file's values as its defaults: the file `args` or the environment name, else the usual one.
pub fn read(cmd: Command, args: impl Iterator<Item = OsString>) -> anyhow::Result<Command> {
    let named = named(args).or_else(|| std::env::var_os("CHORUS_CONFIG").map(PathBuf::from));
    let path = match named {
        Some(path) => path,
        None if Path::new(USUAL).is_file() => USUAL.into(),
        None => return Ok(cmd),
    };
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let cmd = apply(cmd, &text).with_context(|| format!("in {}", path.display()))?;
    if keeps_secrets(&text) && others_read(&path) {
        eprintln!("{} holds a secret and other users of this machine can read it (chmod 600)", path.display());
    }
    Ok(cmd)
}

/// `--config <file>` or `--config=<file>`, wherever it stands.
fn named(mut args: impl Iterator<Item = OsString>) -> Option<PathBuf> {
    while let Some(arg) = args.next() {
        if arg == FLAG {
            return args.next().map(PathBuf::from);
        }
        if let Some(path) = arg.to_str().and_then(|a| a.strip_prefix(FLAG)?.strip_prefix('=')) {
            return Some(path.into());
        }
    }
    None
}

fn apply(cmd: Command, text: &str) -> anyhow::Result<Command> {
    let table: toml::Table = text.parse()?;
    let mut known = HashSet::new();
    let cmd = set(cmd, &table, &mut known)?;
    if let Some(key) = table.keys().find(|k| !known.contains(k.as_str())) {
        anyhow::bail!("`{key}` is no setting; the names are those of the flags (`chorusd serve --help`)");
    }
    Ok(cmd)
}

/// Every flag of `cmd` and its commands that `table` names.
fn set(mut cmd: Command, table: &toml::Table, known: &mut HashSet<String>) -> anyhow::Result<Command> {
    let named: Vec<(String, bool)> = cmd
        .get_arguments()
        .filter_map(|a| Some((a.get_long()?.to_owned(), matches!(a.get_action(), ArgAction::Append))))
        .collect();
    for (long, many) in named {
        let Some(value) = table.get(&long) else { continue };
        let values = values(value, many).with_context(|| format!("`{long}`"))?;
        cmd = cmd.mut_args(|a| if a.get_long() == Some(&long) { filled(a, &values) } else { a });
        known.insert(long);
    }
    let commands: Vec<String> = cmd.get_subcommands().map(|c| c.get_name().to_owned()).collect();
    for name in commands {
        let mut failed = None;
        cmd = cmd.mut_subcommand(name, |c| {
            set(c.clone(), table, known).unwrap_or_else(|e| {
                failed = Some(e);
                c
            })
        });
        if let Some(e) = failed {
            return Err(e);
        }
    }
    Ok(cmd)
}

/// No longer required, as it is given. Not shown by `--help`: it may be a secret.
fn filled(arg: Arg, values: &[&'static OsStr]) -> Arg {
    arg.default_values(values.iter().copied()).hide_default_value(true).required(false)
}

/// A value as it would be typed; `many`: a list is several.
fn values(value: &toml::Value, many: bool) -> anyhow::Result<Vec<&'static OsStr>> {
    let one = |v: &toml::Value| {
        let text = match v {
            toml::Value::String(s) => s.clone(),
            toml::Value::Integer(n) => n.to_string(),
            toml::Value::Float(n) => n.to_string(),
            toml::Value::Boolean(b) => b.to_string(),
            toml::Value::Datetime(_) | toml::Value::Array(_) | toml::Value::Table(_) => {
                anyhow::bail!("must be a text, a number, or true or false")
            }
        };
        // Clap keeps defaults for as long as the program runs, and the file is read once.
        Ok(OsStr::new(Box::leak(text.into_boxed_str())))
    };
    match value {
        toml::Value::Array(list) if many => list.iter().map(one).collect(),
        single => Ok(vec![one(single)?]),
    }
}

/// Whether a key's name says that its value is one (not a file that holds it).
fn keeps_secrets(text: &str) -> bool {
    let secret = |k: &String| ["api-key", "secret", "token", "password"].iter().any(|w| k.ends_with(w));
    text.parse::<toml::Table>().is_ok_and(|t| t.keys().any(secret))
}

#[cfg(unix)]
fn others_read(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0)
}

#[cfg(not(unix))]
const fn others_read(_: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use clap::{Parser, Subcommand};

    use super::*;

    #[derive(Debug, Parser)]
    struct Cli {
        #[arg(long, default_value = "chorus.db")]
        db: PathBuf,
        #[command(subcommand)]
        cmd: Cmd,
    }

    #[derive(Debug, Subcommand)]
    enum Cmd {
        Serve {
            #[arg(long, default_value = "127.0.0.1:4533")]
            listen: std::net::SocketAddr,
            #[arg(long, default_value_t = true, action = ArgAction::Set)]
            watch: bool,
            #[arg(long, default_value_t = 60)]
            every: u32,
            #[arg(long = "trusted-proxy", value_delimiter = ',')]
            trusted: Vec<String>,
            #[arg(long)]
            library: Option<PathBuf>,
        },
        Scan {
            #[arg(long)]
            library: Option<PathBuf>,
        },
    }

    fn parsed(text: &str, args: &[&str]) -> Cli {
        use clap::{CommandFactory, FromArgMatches};
        let cmd = apply(Cli::command(), text).unwrap();
        Cli::from_arg_matches(&cmd.try_get_matches_from(args).unwrap()).unwrap()
    }

    const FILE: &str = "db = \"/data/chorus.db\"\nlisten = \"0.0.0.0:80\"\nwatch = false\nevery = 5\n\
                        trusted-proxy = [\"10.0.0.1\", \"10.0.0.2\"]\nlibrary = \"/music\"\n";

    #[test]
    fn a_file_gives_the_defaults_and_a_flag_wins() {
        let cli = parsed(FILE, &["chorusd", "serve", "--every", "7"]);
        assert_eq!(cli.db, Path::new("/data/chorus.db"));
        let Cmd::Serve { listen, watch, every, trusted, library } = cli.cmd else { panic!("{cli:?}") };
        assert_eq!((listen.port(), watch, every), (80, false, 7));
        assert_eq!(trusted, ["10.0.0.1", "10.0.0.2"]);
        assert_eq!(library.as_deref(), Some(Path::new("/music")));

        let cli = parsed(FILE, &["chorusd", "scan"]);
        let Cmd::Scan { library } = cli.cmd else { panic!("{cli:?}") };
        assert_eq!(library.as_deref(), Some(Path::new("/music")), "a name counts for every command that has it");
    }

    #[test]
    fn what_is_no_setting_is_said() {
        use clap::CommandFactory;
        let said = |text: &str| format!("{:#}", apply(Cli::command(), text).unwrap_err());
        assert!(said("lisen = \"x\"").contains("`lisen`"));
        assert!(said("every = [1, 2]").contains("`every`"));
        assert!(said("not toml").contains("TOML parse error"));
    }

    #[test]
    fn the_file_is_named_by_the_flag() {
        let of = |args: &[&str]| named(args.iter().map(OsString::from));
        assert_eq!(of(&["chorusd", "--config", "a.toml", "serve"]), Some("a.toml".into()));
        assert_eq!(of(&["chorusd", "serve", "--config=b.toml"]), Some("b.toml".into()));
        assert_eq!(of(&["chorusd", "serve", "--configure"]), None);
        assert!(keeps_secrets("lastfm-api-key = \"x\"") && !keeps_secrets("server-key = \"a/path\""));
    }
}
