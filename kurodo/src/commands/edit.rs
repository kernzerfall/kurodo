use anyhow::Result;
use kurodo_core::kura::snippet;
use kurodo_core::{Kura, NoteRef};

use crate::editor;

pub enum Outcome {
    Saved,
    Unchanged,
    Cancelled,
}

pub fn run(kura: &mut Kura, id: &str) -> Result<()> {
    let at = super::find(kura, id)?.at;
    let message = match edit_at(kura, at)? {
        Outcome::Saved => "saved",
        Outcome::Unchanged => "no changes",
        Outcome::Cancelled => "cancelled, note left as it was",
    };
    println!("{message}");
    Ok(())
}

/// Opens the note in the editor and writes the result back.
pub fn edit_at(kura: &mut Kura, at: NoteRef) -> Result<Outcome> {
    let note = kura.note(at).expect("NoteRef points at a note");
    let nt = kura.notetype(&note).clone();
    let context = format!("Editing {}", super::show::describe(&note));
    let text = snippet::note_text(kura.note_node(at)) + &snippet::help(&nt, &context);

    let Some(edited) = editor::edit_note(&nt, &text, note.id.as_deref())? else {
        return Ok(Outcome::Cancelled);
    };
    if !kura.replace_note(at, edited) {
        return Ok(Outcome::Unchanged);
    }
    kura.save()?;
    Ok(Outcome::Saved)
}
