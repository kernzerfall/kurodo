//! A note as it should look in Anki: fields rendered to HTML, id field
//! added, deck and tags resolved.

use crate::error::{Error, Result};
use crate::kura::notetype::FieldDef;
use crate::kura::{ID_FIELD, Note, NoteType};
use crate::markup;
use crate::pitch::{self, PitchError};

#[derive(Debug, Clone)]
pub struct Rendered {
    pub id: String,
    /// Note type name in Anki.
    pub model: String,
    /// Full Anki deck, kura name included.
    pub deck: String,
    pub tags: Vec<String>,
    /// Anki field name → HTML, including the id field.
    pub fields: Vec<(String, String)>,
    /// Short label for messages.
    pub label: String,
}

impl Rendered {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Values of the note type's duplicate key, as rendered.
    pub fn key(&self, nt: &NoteType) -> Vec<String> {
        nt.dupe_key.iter().map(|f| self.field(f).unwrap_or_default().to_owned()).collect()
    }
}

/// One field as Anki stores it: markup applied, or a pitch graph drawn.
pub fn render_field(field: &FieldDef, note: &Note) -> Result<String, PitchError> {
    let value = note.field(&field.name);
    match &field.pitch_of {
        Some(reading) => pitch::to_svg(value, &markup::to_plain(note.field(reading))),
        None => Ok(markup::to_html(value, field.markup)),
    }
}

pub fn render(nt: &NoteType, note: &Note) -> Result<Rendered> {
    let id = note.id.clone().ok_or_else(|| Error::NoteWithoutId { location: note.location() })?;
    let deck = note.anki_deck.clone();

    let fields = nt
        .fields
        .iter()
        .map(|f| {
            let html =
                render_field(f, note).map_err(|source| Error::Field { location: note.location(), source })?;
            Ok((f.name.clone(), html))
        })
        .chain([Ok((ID_FIELD.to_owned(), id.clone()))])
        .collect::<Result<_>>()?;

    let mut tags: Vec<String> = Vec::new();
    for tag in &note.tags {
        if !tags.contains(tag) {
            tags.push(tag.clone());
        }
    }

    Ok(Rendered {
        label: format!("{} ({id})", note.title(nt)),
        model: nt.name.clone(),
        id,
        deck,
        tags,
        fields,
    })
}
