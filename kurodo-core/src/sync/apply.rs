//! Sending a [`Plan`] to Anki.
//!
//! Order matters: note types first (notes need their fields), then media
//! and decks, then new notes in one `addNotes` call, then all note updates
//! batched through `multi`, then note deletions, and empty decks last.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value, json};

use crate::anki::{Action, AnkiConnect, Result, TemplateSides};

use super::Rendered;
use super::plan::{Change, NoteUpdate, Plan};

/// Something [`apply`] could not do, though the rest of the plan went through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Anki refused to add this note (its label).
    NotAdded { label: String },
    /// A deck planned for deletion still had cards right before.
    DeckKept { deck: String, cards: usize },
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::NotAdded { label } => write!(f, "could not add {label}"),
            Failure::DeckKept { deck, cards } => write!(f, "kept deck {deck}: it still has {cards} card(s)"),
        }
    }
}

/// Applies the plan; returns what Anki refused (notes it didn't add, decks
/// that turned out not to be empty).
pub fn apply(anki: &AnkiConnect, plan: &Plan) -> Result<Vec<Failure>> {
    for change in &plan.changes {
        apply_one(anki, change)?;
    }

    let new_notes: Vec<&Rendered> = plan
        .changes
        .iter()
        .filter_map(|c| match c {
            Change::AddNote(note) => Some(note),
            _ => None,
        })
        .collect();
    let failed = add_notes(anki, &new_notes)?;

    let updates: Vec<Action> = plan
        .changes
        .iter()
        .filter_map(|c| match c {
            Change::UpdateNote(update) => Some(update_actions(update)),
            _ => None,
        })
        .flatten()
        .collect();
    anki.multi(&updates)?;

    for change in &plan.changes {
        if let Change::DeleteNotes { notes, .. } = change {
            let ids: Vec<u64> = notes.iter().map(|(nid, _)| *nid).collect();
            anki.delete_notes(&ids)?;
        }
    }

    let mut failed = failed;
    for change in &plan.changes {
        if let Change::DeleteDeck(deck) = change {
            // deleteDecks would take any cards along; look again right before.
            let cards = anki.cards_in_deck(deck)?;
            match cards.is_empty() {
                true => anki.delete_decks(&[deck])?,
                false => failed.push(Failure::DeckKept { deck: deck.clone(), cards: cards.len() }),
            }
        }
    }
    Ok(failed)
}

/// Note type, media and deck changes, one request each.
fn apply_one(anki: &AnkiConnect, change: &Change) -> Result<()> {
    match change {
        Change::CreateModel(nt) => anki.create_model(nt),
        Change::AddField { model, field, index } => anki.add_field(model, field, *index),
        Change::AddTemplate { model, template: t } => anki.add_template(model, &t.name, &t.front, &t.back),
        Change::UpdateTemplates { model, templates } => {
            let sides: BTreeMap<String, TemplateSides> = templates
                .iter()
                .map(|t| (t.name.clone(), TemplateSides { front: t.front.clone(), back: t.back.clone() }))
                .collect();
            anki.update_templates(model, &sides)
        }
        Change::UpdateStyling { model, css } => anki.update_styling(model, css),
        Change::StoreMedia { name, path } => anki.store_media(name, path),
        Change::CreateDeck(deck) => anki.create_deck(deck),
        Change::AddNote(_) | Change::UpdateNote(_) | Change::DeleteNotes { .. } | Change::DeleteDeck(_) => {
            Ok(())
        }
    }
}

fn fields_json(fields: &[(String, String)]) -> Value {
    Value::Object(fields.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect::<Map<_, _>>())
}

fn add_notes(anki: &AnkiConnect, notes: &[&Rendered]) -> Result<Vec<Failure>> {
    if notes.is_empty() {
        return Ok(Vec::new());
    }
    let payload: Vec<Value> = notes
        .iter()
        .map(|note| {
            json!({
                "deckName": note.deck,
                "modelName": note.model,
                "fields": fields_json(&note.fields),
                "tags": note.tags,
                "options": { "allowDuplicate": true },
            })
        })
        .collect();
    let results = anki.add_notes(&payload)?;
    Ok(notes
        .iter()
        .zip(results)
        .filter(|(_, result)| result.is_none())
        .map(|(note, _)| Failure::NotAdded { label: note.label.clone() })
        .collect())
}

fn update_actions(update: &NoteUpdate) -> Vec<Action> {
    let fields = (!update.fields.is_empty()).then(|| Action {
        action: "updateNoteFields",
        params: json!({ "note": { "id": update.nid, "fields": fields_json(&update.fields) } }),
    });
    let tags = (!update.add_tags.is_empty()).then(|| Action {
        action: "addTags",
        params: json!({ "notes": [update.nid], "tags": update.add_tags.join(" ") }),
    });
    let deck = update.move_to.as_ref().map(|(cards, deck)| Action {
        action: "changeDeck",
        params: json!({ "cards": cards, "deck": deck }),
    });
    [fields, tags, deck].into_iter().flatten().collect()
}
