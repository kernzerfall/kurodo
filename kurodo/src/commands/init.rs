//! `kurodo init --from-apkg`: a one-time bootstrap of a **new** kura from an
//! Anki package. It refuses any directory that has content or lies inside a
//! kura, and creates every file new, so it can't write Anki's state over a
//! kura: changes flow kura → Anki only.

use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use kurodo_core::apkg::{self, ApkgError, BootstrapOptions, NewKura};
use kurodo_core::kura::{CONFIG_FILE, DECKS_DIR};
use kurodo_core::{Error, Kura};

use crate::cli::InitArgs;

pub fn run(args: &InitArgs) -> Result<()> {
    let existed = check_target(&args.dir)?;
    let package =
        File::open(&args.from_apkg).with_context(|| format!("reading {}", args.from_apkg.display()))?;
    let options = BootstrapOptions {
        name: args.name.clone(),
        source: args.from_apkg.file_name().map(|name| name.to_string_lossy().into_owned()),
    };
    let mut new = apkg::bootstrap(BufReader::new(package), &options).map_err(|err| match err {
        Error::Apkg(err @ ApkgError::NoCommonDeck { .. }) => anyhow!("{err}; name the kura with --name"),
        other => other.into(),
    })?;

    if let Err(err) = write(&mut new, &args.dir) {
        clean_up(&args.dir, existed);
        return Err(err);
    }
    new.warnings.iter().for_each(|warning| println!("  ! {warning}"));

    let kura = Kura::open(&args.dir)?;
    let mut issues = kura.issues();
    issues.sort_by_key(|issue| issue.severity);
    issues.iter().for_each(|issue| println!("{issue}"));

    let deck_files = new.files.keys().filter(|path| path.starts_with(DECKS_DIR)).count();
    println!(
        "created kura {:?} in {}: {} notes in {deck_files} deck files, {} note types, {} media file(s)",
        new.name,
        args.dir.display(),
        new.notes,
        new.notetypes,
        new.media_names().count()
    );
    println!(
        "From now on the kura is the source of truth: `kurodo sync` sends it to Anki and adopts \
         notes already there with the same first field. Nothing goes from Anki back into it."
    );
    Ok(())
}

/// The target must be new or empty, and outside every kura. Returns
/// whether it existed.
fn check_target(dir: &Path) -> Result<bool> {
    let absolute = std::path::absolute(dir)?;
    if let Some(kura) = absolute.ancestors().find(|d| d.join(CONFIG_FILE).is_file()) {
        bail!(
            "{} is inside the kura at {}; init only creates new kuras, it never writes into an existing one",
            dir.display(),
            kura.display()
        );
    }
    if !dir.exists() {
        return Ok(false);
    }
    let mut entries = std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?;
    if entries.next().is_some() {
        bail!("{} is not empty; init only creates a new kura in a new or empty directory", dir.display());
    }
    Ok(true)
}

fn write(new: &mut NewKura<BufReader<File>>, dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("writing {}", dir.display()))?;
    for (rel, text) in &new.files {
        let mut file = create_new(&dir.join(rel))?;
        file.write_all(text.as_bytes()).with_context(|| format!("writing {}", rel.display()))?;
    }
    let media: Vec<String> = new.media_names().map(str::to_owned).collect();
    for name in media {
        let rel = NewKura::<BufReader<File>>::media_path(&name);
        let mut out = BufWriter::new(create_new(&dir.join(&rel))?);
        new.copy_media(&name, &mut out)?;
        out.flush().with_context(|| format!("writing {}", rel.display()))?;
    }
    Ok(())
}

/// Never overwrites: every file of a new kura is new.
fn create_new(path: &Path) -> Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("writing {}", parent.display()))?;
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("writing {}", path.display()))
}

/// After a failed write: the directory was new or empty, so all of it is ours.
fn clean_up(dir: &Path, existed: bool) {
    let _ = match existed {
        false => std::fs::remove_dir_all(dir),
        true => std::fs::read_dir(dir).map(|entries| {
            for path in entries.flatten().map(|e| e.path()) {
                let _ =
                    if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            }
        }),
    };
}
