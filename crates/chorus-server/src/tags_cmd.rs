//! `chorusd tags …`: the files' own tags from the server's shell (docs/design/TAGS-AND-RENAMER.md). The same plan,
//! writing and way back as the web app's; here files are named by where they lie.

use std::path::{Path, PathBuf};

use anyhow::Context;
use chorus_domain::library_op::{ItemChange, ItemState, OpKind};
use chorus_domain::tags::{TagField, TagSet};
use chorus_services::Services;
use chorus_services::art::ArtCache;
use chorus_services::hearing::Ears;
use chorus_services::library_files::ops::{Fill, TagWrites, USUAL};
use chorus_store::{OpItem, OpRow, Store};

use crate::sink_cmd::user_id;

/// Writes listed.
const RECENT: u32 = 50;

#[derive(Debug, clap::Args)]
pub struct TagsArgs {
    /// Where `serve` keeps its art cache (default: `art-cache/` next to the database): covers written into files.
    #[arg(long, env = "CHORUS_ART_CACHE", global = true)]
    art_cache: Option<PathBuf>,
    /// The ffmpeg binary: it makes sure that a written file still has the same audio.
    #[arg(long, env = "CHORUS_FFMPEG", default_value = "ffmpeg", global = true)]
    ffmpeg: PathBuf,
    #[command(subcommand)]
    cmd: TagsCmd,
}

#[derive(Debug, clap::Subcommand)]
enum TagsCmd {
    /// What files hold in their tags now.
    Show {
        /// Songs or folders of the library.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Only these tags (`title,artist,…`; the names are in docs/design/TAGS-AND-RENAMER.md).
        #[arg(long, value_delimiter = ',', value_parser = parse_field)]
        fields: Vec<TagField>,
    },
    /// What writing would change. Nothing is written; `apply` does that, within 24 hours.
    Preview {
        /// Songs or folders of the library.
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Write what the library says of these tags. Left out: title, artist, album, `album_artist`, `track_number`,
        /// `disc_number` and date.
        #[arg(long, value_delimiter = ',', value_parser = parse_field, conflicts_with = "set")]
        fields: Vec<TagField>,
        /// With `cover` among the fields: put the album's cover in the place of the one a file has, too. The old one is
        /// kept, and `undo` puts it back.
        #[arg(long, requires = "fields")]
        replace_cover: bool,
        /// Write this value into every file instead: `genre=Dubstep`. Twice for two values of a tag; nothing after
        /// the `=` takes the tag out.
        #[arg(long, value_name = "TAG=VALUE", value_parser = parse_set)]
        set: Vec<(TagField, String)>,
        /// Who the change is recorded as.
        #[arg(long, default_value = "owner")]
        by: String,
    },
    /// Write a preview into the files, then scan them.
    Apply {
        /// The id `preview` printed.
        id: String,
    },
    /// Take a write back: in all its files, or in none when one was changed since.
    Undo {
        /// The id, as `list` prints it.
        id: String,
        /// Only in this file, by its number in `log` (repeatable).
        #[arg(long = "file", value_name = "NUMBER")]
        files: Vec<u32>,
        #[arg(long, default_value = "owner")]
        by: String,
    },
    /// The newest writes.
    List,
    /// One preview or write, file by file.
    Log { id: String },
}

fn parse_field(s: &str) -> Result<TagField, String> {
    TagField::parse(s.trim()).ok_or_else(|| {
        let known: Vec<&str> = TagField::ALL.iter().map(|f| f.as_str()).collect();
        format!("there is no tag `{s}`; one of {}", known.join(", "))
    })
}

fn parse_set(s: &str) -> Result<(TagField, String), String> {
    let (field, value) = s.split_once('=').ok_or_else(|| format!("`{s}` is not TAG=VALUE"))?;
    Ok((parse_field(field)?, value.trim().to_owned()))
}

/// Every tag once with all its values, in the order they were given; an empty one alone takes the tag out.
fn sets(given: Vec<(TagField, String)>) -> Vec<TagSet> {
    let mut out: Vec<TagSet> = Vec::new();
    for (field, value) in given {
        let at = out.iter().position(|s| s.field == field).unwrap_or_else(|| {
            out.push(TagSet { field, values: Vec::new() });
            out.len() - 1
        });
        if !value.is_empty() {
            out[at].values.push(value);
        }
    }
    out
}

fn over(fill: Fill) -> anyhow::Result<Fill> {
    fill.replacing().context("--replace-cover needs `cover` among the --fields")
}

fn whole(paths: &[PathBuf]) -> anyhow::Result<Vec<PathBuf>> {
    paths.iter().map(|p| std::path::absolute(p).with_context(|| format!("reading the path {}", p.display()))).collect()
}

/// `art_dir`: where the art cache is when no flag says.
pub async fn run(store: &Store, art_dir: &Path, args: TagsArgs) -> anyhow::Result<()> {
    let dir = args.art_cache.as_deref().unwrap_or(art_dir);
    // The server keeps the cache in its size; this only reads and adds.
    let art = ArtCache::new(dir, u64::MAX).with_context(|| format!("preparing the art cache {}", dir.display()))?;
    let ears = Ears::new(args.ffmpeg, None);
    let services = Services::new(store);
    let tags = services.tag_writes();
    match args.cmd {
        TagsCmd::Show { paths, fields } => show(&tags, &whole(&paths)?, &fields).await,
        TagsCmd::Preview { paths, fields, replace_cover, set, by } => {
            let fill = match (set.is_empty(), fields.is_empty()) {
                (false, _) => Fill::Typed(sets(set)),
                (true, true) => Fill::Library(USUAL.to_vec()),
                (true, false) => Fill::Library(fields),
            };
            let fill = if replace_cover { over(fill)? } else { fill };
            let op = tags.plan_under(&art, user_id(store, &by).await?, &whole(&paths)?, &fill).await?;
            log(&tags, &op).await?;
            if op.counts.planned > 0 {
                println!("write it with: chorusd tags apply {}", op.uuid);
            }
            Ok(())
        }
        TagsCmd::Apply { id } => write(store, &tags, (&art, &ears), &id).await,
        TagsCmd::Undo { id, files, by } => {
            let only = (!files.is_empty()).then_some(files.as_slice());
            let back = tags.plan_back(user_id(store, &by).await?, &id, only).await?;
            write(store, &tags, (&art, &ears), &back.uuid).await
        }
        TagsCmd::List => {
            let ops = tags.library_ops(OpKind::TagWrite, RECENT).await?;
            if ops.is_empty() {
                println!("no tags were written yet");
            }
            for op in &ops {
                println!("{}", line(op));
            }
            Ok(())
        }
        TagsCmd::Log { id } => {
            let op = tags.library_op(&id).await?.filter(|o| o.kind == OpKind::TagWrite);
            log(&tags, &op.with_context(|| format!("no tag write `{id}`"))?).await
        }
    }
}

async fn show(tags: &TagWrites<'_>, paths: &[PathBuf], fields: &[TagField]) -> anyhow::Result<()> {
    let fields = if fields.is_empty() { TagField::ALL } else { fields };
    for file in tags.held_under(paths, fields).await? {
        println!("{}", file.path.as_path().display());
        for t in &file.tags {
            println!("    {}: {}", t.field, t.values.join("; "));
        }
        if let Some(note) = &file.note {
            println!("    ! {note}");
        }
    }
    Ok(())
}

/// Write the plan `id`, tell how each file went, and let the library read them again.
async fn write(store: &Store, tags: &TagWrites<'_>, (art, ears): (&ArtCache, &Ears), id: &str) -> anyhow::Result<()> {
    let op = tags.write(art, ears, id).await?;
    crate::scan_dirs_and_relink(store, ears).await?;
    log(tags, &op).await?;
    if op.counts.done > 0 {
        println!("take it back with: chorusd tags undo {}", op.uuid);
    }
    anyhow::ensure!(op.counts.failed == 0, "{} files were not written; they are as they were", op.counts.failed);
    Ok(())
}

async fn log(tags: &TagWrites<'_>, op: &OpRow) -> anyhow::Result<()> {
    for i in tags.library_op_items(op.id, None, None, u32::MAX).await? {
        if i.item.state != ItemState::Unchanged {
            print_item(&i);
        }
    }
    println!("{}", line(op));
    Ok(())
}

fn print_item(i: &OpItem) {
    println!("{:>4}  {}  ({})", i.seq, i.item.path.as_path().display(), i.item.state);
    if let ItemChange::Tags { changes } = &i.item.change {
        for c in changes {
            println!("        {}: {} → {}", c.field, value(c.field, &c.before), value(c.field, &c.after));
        }
    }
    if let Some(note) = &i.item.note {
        println!("        ! {note}");
    }
}

/// A picture is known by its bytes' hash, which tells a person nothing.
fn value(field: TagField, values: &[String]) -> String {
    match (values.is_empty(), field) {
        (true, _) => "nothing".to_owned(),
        (false, TagField::Cover) => "the album's cover".to_owned(),
        (false, _) => values.join("; "),
    }
}

/// `<id>  2026-12-24  done  12 written, 1 refused  Burial/Untrue/01.flac`.
fn line(op: &OpRow) -> String {
    let n = op.counts;
    let counts: Vec<String> = [
        (n.planned, "to write"),
        (n.done, "written"),
        (n.unchanged, "right already"),
        (n.refused, "refused"),
        (n.failed, "failed"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, what)| format!("{count} {what}"))
    .collect();
    let mut parts = vec![op.uuid.clone(), when(op.created_at.0), op.state.to_string(), counts.join(", ")];
    parts.extend(op.undoes.as_ref().map(|id| format!("takes back {id}")));
    parts.extend(op.undone_by.as_ref().map(|id| format!("taken back by {id}")));
    parts.extend(op.first.clone());
    parts.join("  ")
}

/// `YYYY-MM-DD HH:MM` (UTC) from Unix milliseconds.
fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map_or_else(|| "?".to_owned(), |t| t.format("%Y-%m-%d %H:%M").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_tags_are_gathered_by_name() {
        let given = ["genre=Dubstep", "comment=", "genre = Ambient = quiet"].map(|s| parse_set(s).unwrap());
        assert_eq!(
            sets(given.to_vec()),
            [
                TagSet { field: TagField::Genre, values: vec!["Dubstep".into(), "Ambient = quiet".into()] },
                TagSet { field: TagField::Comment, values: vec![] },
            ]
        );
        assert!(parse_set("genre").unwrap_err().contains("TAG=VALUE"));
        assert!(parse_set("colour=red").unwrap_err().contains("album_artist"), "it names the ones there are");
    }
}
