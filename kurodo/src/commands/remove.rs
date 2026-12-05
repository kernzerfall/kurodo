use anyhow::Result;

use kurodo_core::{Kura, Note};

pub fn run(kura: &mut Kura, ids: &[String]) -> Result<()> {
    // Resolve every id before changing anything, so a typo removes nothing.
    let mut notes: Vec<Note> = ids.iter().map(|id| super::find(kura, id)).collect::<Result<_>>()?;
    // Remove from the back of each file, so earlier positions stay valid.
    notes.sort_by_key(|note| std::cmp::Reverse((note.at.file, note.at.index)));
    notes.dedup_by_key(|note| note.at);

    for note in &notes {
        let title = note.title(kura.notetype(note));
        kura.remove_note(note.at);
        println!("removed {title} ({}) from {}", note.id.as_deref().unwrap_or("new"), note.file.display());
    }
    kura.save()?;
    println!("Anki keeps its copies until `kurodo sync --prune`.");
    Ok(())
}
