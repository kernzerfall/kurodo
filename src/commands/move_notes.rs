use anyhow::{Context, Result};

use crate::cli::MoveArgs;
use crate::kura::Kura;

pub fn run(kura: &mut Kura, args: &MoveArgs) -> Result<()> {
    let target = args.to.as_deref().map(|spec| kura.resolve_file(spec)).transpose()?;
    // Full ids, resolved up front: positions change as notes move.
    let ids: Vec<String> = args
        .ids
        .iter()
        .map(|id| kura.find(id)?.id.context("note has no id yet; run `kurodo sync` first"))
        .collect::<Result<_>>()?;

    for id in &ids {
        let mut at = kura.find(id)?.at;
        if let Some(file) = target {
            at = kura.move_note(at, file)?;
        }
        if let Some(deck) = &args.deck {
            kura.set_deck(at, Some(deck))?;
        }
        if args.file_deck {
            kura.set_deck(at, None)?;
        }
        let note = kura.note(at).expect("note was just moved here");
        println!(
            "{} ({id}) → {} · deck {}",
            note.title(kura.notetype(&note)),
            note.file.display(),
            note.anki_deck
        );
    }
    kura.save()?;
    Ok(())
}
