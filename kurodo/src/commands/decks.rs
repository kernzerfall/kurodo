use anyhow::Result;

use kurodo_core::Kura;
use kurodo_core::kura::depot;

use crate::columns;

pub fn run_decks(kura: &Kura) -> Result<()> {
    let header = ["FILE", "NOTETYPE", "ANKI DECK", "NOTES"].map(str::to_owned).to_vec();
    let rows = kura.files.iter().map(|file| {
        vec![
            file.rel.display().to_string(),
            file.notetype().unwrap_or("?").to_owned(),
            depot::anki_deck(&kura.config.name, file.deck()),
            file.note_count().to_string(),
        ]
    });
    columns::print(&[header].into_iter().chain(rows).collect::<Vec<_>>());
    Ok(())
}

pub fn run_types(kura: &Kura) -> Result<()> {
    let header = ["SLUG", "ANKI NAME", "FIELDS", "TEMPLATES"].map(str::to_owned).to_vec();
    let rows = kura.notetypes.values().map(|nt| {
        let fields: Vec<String> = nt
            .fields
            .iter()
            .map(|f| if f.markup { format!("{}*", f.name) } else { f.name.clone() })
            .collect();
        let templates: Vec<&str> = nt.templates.iter().map(|t| t.name.as_str()).collect();
        vec![nt.slug.clone(), nt.name.clone(), fields.join(" "), templates.join(", ")]
    });
    columns::print(&[header].into_iter().chain(rows).collect::<Vec<_>>());
    println!("(* = field with markup)");
    Ok(())
}
