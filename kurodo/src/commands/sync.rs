//! `kurodo sync`: the library does every step; this prints as it goes.

use anyhow::Result;
use kurodo_core::sync::{self, Warning};
use kurodo_core::{Error, Kura};

use crate::cli::SyncArgs;

pub fn run(kura: &mut Kura, args: SyncArgs) -> Result<()> {
    let warnings = sync::preflight(kura).inspect_err(|err| {
        if let Error::InvalidKura { errors } = err {
            errors.iter().for_each(|issue| eprintln!("{issue}"));
        }
    })?;
    warnings.iter().for_each(|issue| println!("  ! {}: {}", issue.location, issue.message));

    let anki = sync::connect(kura)?;
    for path in sync::assign_ids(kura, !args.dry_run)? {
        println!("  assigned new ids in {}", path.display());
    }

    let plan = sync::plan(kura, &anki, args.prune)?;
    plan.warnings.iter().for_each(|warning| println!("  ! {}", warning_text(warning)));
    plan.changes.iter().for_each(|change| println!("  {change}"));

    if args.dry_run {
        println!("(dry run) {}", plan.summary());
        return Ok(());
    }
    let failures = sync::apply(&anki, &plan)?;
    failures.iter().for_each(|failure| println!("  ! {failure}"));
    println!("{}", plan.summary());

    if args.ankiweb {
        anki.sync_ankiweb()?;
        println!("synced with AnkiWeb");
    }
    Ok(())
}

/// A plan warning, with hints in terms of kurodo's flags.
fn warning_text(warning: &Warning) -> String {
    match warning {
        Warning::Orphans { notes } => format!(
            "{} note(s) in Anki are no longer in the kura (sync --prune deletes them): {}",
            notes.len(),
            Warning::orphan_labels(notes)
        ),
        other => other.to_string(),
    }
}
