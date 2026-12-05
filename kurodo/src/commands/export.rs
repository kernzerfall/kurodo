use anyhow::Result;
use serde_json::{Map, Value, json};

use kurodo_core::Kura;
use kurodo_core::sync::render_field;

/// All notes as a JSON array, fields rendered exactly as `sync` sends them.
pub fn run(kura: &Kura) -> Result<()> {
    let notes = kura
        .notes()
        .iter()
        .map(|note| {
            let nt = kura.notetype(note);
            let fields = nt
                .fields
                .iter()
                .map(|f| Ok((f.name.clone(), Value::String(render_field(f, note)?))))
                .collect::<Result<Map<String, Value>>>()?;
            Ok(json!({
                "id": note.id,
                "notetype": note.notetype,
                "deck": note.deck,
                "anki_deck": note.anki_deck,
                "tags": note.tags,
                "fields": fields,
            }))
        })
        .collect::<Result<Vec<Value>>>()?;
    println!("{}", serde_json::to_string_pretty(&notes)?);
    Ok(())
}
