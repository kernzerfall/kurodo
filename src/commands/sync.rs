use anyhow::{Result, bail};

use crate::anki::AnkiConnect;
use crate::cli::SyncArgs;
use crate::kura::Kura;
use crate::sync;

pub fn run(kura: &mut Kura, args: SyncArgs) -> Result<()> {
    let (errors, warnings): (Vec<_>, Vec<_>) = kura.issues().into_iter().partition(|issue| issue.is_error());
    if !errors.is_empty() {
        errors.iter().for_each(|issue| eprintln!("{issue}"));
        bail!("{} error(s) in the kura; nothing was synced", errors.len());
    }
    warnings.iter().for_each(|issue| println!("  ! {}: {}", issue.location, issue.message));

    let anki = AnkiConnect::new(&kura.config.anki_url);
    anki.version()?;

    // New notes get their ids before anything reaches Anki, so a failed
    // sync can't leave notes in Anki that the kura doesn't know.
    if kura.assign_missing_ids() > 0 && !args.dry_run {
        for path in kura.save()? {
            println!("  assigned new ids in {}", path.display());
        }
    }

    let plan = sync::plan(kura, &anki, args.prune)?;
    plan.warnings.iter().for_each(|warning| println!("  ! {warning}"));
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
