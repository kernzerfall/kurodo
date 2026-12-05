use anyhow::Result;

use kurodo_core::kura::snippet;
use kurodo_core::sync::render;
use kurodo_core::{Kura, Note};

pub fn run(kura: &Kura, id: &str, html: bool) -> Result<()> {
    let note = super::find(kura, id)?;
    println!("// {}", describe(&note));
    if html {
        for (field, value) in render(kura.notetype(&note), &note)?.fields {
            println!("{field}: {value}");
        }
    } else {
        print!("{}", snippet::note_text(kura.note_node(note.at)));
    }
    Ok(())
}

/// `decks/core.kdl:#3 · deck my-kura::Vocab · tags lang`
pub fn describe(note: &Note) -> String {
    format!(
        "{} · deck {} · tags {}",
        note.location(),
        note.anki_deck,
        match note.tags.is_empty() {
            true => "(none)".to_owned(),
            false => note.tags.join(" "),
        }
    )
}
