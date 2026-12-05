//! `kurodo-apkg export`: the library builds the package; this finds the
//! kura, picks the notes and the timestamp, and writes the file.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use kurodo_apkg as apkg;
use kurodo_core::query::Query;
use kurodo_core::{Error, Kura, Note, sync};

use crate::cli::{ExportArgs, PackageFormat};
use crate::locate;

pub fn run(args: &ExportArgs) -> Result<()> {
    let kura = &Kura::open(&locate::kura_root(args.kura.as_deref())?)?;
    let warnings = match sync::preflight(kura) {
        Ok(warnings) => warnings,
        Err(Error::InvalidKura { errors }) => {
            errors.iter().for_each(|issue| eprintln!("{issue}"));
            bail!("{} error(s) in the kura; nothing was exported", errors.len());
        }
        Err(err) => return Err(err.into()),
    };
    warnings.iter().for_each(|issue| println!("  ! {}: {}", issue.location, issue.message));

    let query = Query::parse(&args.query.join(" "));
    let notes: Vec<Note> = kura.notes().into_iter().filter(|note| query.matches(note)).collect();
    if notes.is_empty() {
        bail!("no notes to export");
    }
    let without_id = notes.iter().filter(|note| note.id.is_none()).count();
    if without_id > 0 {
        bail!(
            "{without_id} note(s) have no id yet, and a package needs ids that stay the same; \
             `kurodo sync` gives them one"
        );
    }

    let timestamp = match args.timestamp {
        Some(timestamp) => timestamp,
        None => last_commit_time(&kura.root)?,
    };
    let format = match args.format {
        PackageFormat::Legacy => apkg::Format::Legacy,
        PackageFormat::Latest => apkg::Format::Latest,
    };
    let package = apkg::build(kura, &notes, &apkg::Options { timestamp, format })?;
    write_atomically(&args.output, |out| Ok(package.write(out)?))?;

    let media = package.media_names().count();
    println!(
        "wrote {}: {} notes, {} cards, {media} media file(s)",
        args.output.display(),
        package.note_count(),
        package.card_count()
    );
    Ok(())
}

/// Writes through a temporary file next to `path`, so a failed export
/// leaves no half-written package behind.
fn write_atomically(
    path: &Path,
    write: impl FnOnce(BufWriter<File>) -> Result<BufWriter<File>>,
) -> Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".part");
    let temp = PathBuf::from(temp);
    let file = File::create(&temp).with_context(|| format!("writing {}", temp.display()))?;
    let result = write(BufWriter::new(file)).and_then(|mut out| {
        out.flush().with_context(|| format!("writing {}", temp.display()))?;
        std::fs::rename(&temp, path).with_context(|| format!("writing {}", path.display()))
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// When the kura last changed in git: the default timestamp, so every
/// export of one commit gives the same package.
fn last_commit_time(root: &Path) -> Result<i64> {
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(root).args(args).output();
    let no_time = "no timestamp for the package: the kura is not in a git repository with commits; \
                   pass --timestamp SECONDS or set SOURCE_DATE_EPOCH";
    let output = git(&["log", "-1", "--format=%ct", "--", "."]).context(no_time)?;
    let time = String::from_utf8_lossy(&output.stdout).trim().parse::<i64>().ok();
    let Some(time) = time.filter(|_| output.status.success()) else { bail!(no_time) };

    if git(&["status", "--porcelain", "--", "."]).is_ok_and(|status| !status.stdout.is_empty()) {
        eprintln!(
            "warning: the kura has uncommitted changes, but the package carries the last commit's time; \
             Anki won't update notes imported from an earlier package of that commit"
        );
    }
    Ok(time)
}
