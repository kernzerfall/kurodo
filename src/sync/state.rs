//! What Anki currently has, read into plain values for planning.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::Result;

use crate::anki::{AnkiConnect, TemplateSides};
use crate::kura::ID_FIELD;
use crate::kura::depot;

/// A note type as it exists in Anki.
#[derive(Debug, Clone, Default)]
pub struct ModelState {
    pub fields: Vec<String>,
    pub templates: BTreeMap<String, TemplateSides>,
    pub css: String,
}

/// A note as it exists in Anki.
#[derive(Debug, Clone, Default)]
pub struct AnkiNote {
    pub nid: u64,
    pub fields: HashMap<String, String>,
    pub tags: Vec<String>,
    pub cards: Vec<u64>,
    /// Decks its cards are in.
    pub decks: BTreeSet<String>,
    /// Cards Anki could not load (deck missing?); their deck is unknown.
    pub unreadable_cards: usize,
}

impl AnkiNote {
    /// The kurodo id stored in the hidden field, if any.
    pub fn id(&self) -> Option<&str> {
        self.field(ID_FIELD).filter(|id| !id.is_empty())
    }

    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }
}

pub fn fetch_model(anki: &AnkiConnect, model: &str) -> Result<ModelState> {
    Ok(ModelState {
        fields: anki.model_field_names(model)?,
        templates: anki.model_templates(model)?,
        css: anki.model_styling(model)?,
    })
}

pub fn fetch_notes(anki: &AnkiConnect, model: &str) -> Result<Vec<AnkiNote>> {
    let infos = anki.notes_of_model(model)?;
    let cards: Vec<(u64, u64)> =
        infos.iter().flat_map(|info| info.cards.iter().map(|&card| (info.note_id, card))).collect();
    let card_ids: Vec<u64> = cards.iter().map(|&(_, card)| card).collect();
    let mut decks_by_note = HashMap::<u64, BTreeSet<String>>::new();
    let mut unreadable_by_note = HashMap::<u64, usize>::new();
    // Results come in request order; an unreadable card has no `note`, so
    // the note is taken from the request.
    for (&(nid, _), card) in cards.iter().zip(anki.cards_info(&card_ids)?) {
        match card {
            Some(card) => {
                decks_by_note.entry(card.note).or_default().insert(card.deck_name);
            }
            None => *unreadable_by_note.entry(nid).or_default() += 1,
        }
    }
    Ok(infos
        .into_iter()
        .map(|info| AnkiNote {
            decks: decks_by_note.get(&info.note_id).cloned().unwrap_or_default(),
            unreadable_cards: unreadable_by_note.get(&info.note_id).copied().unwrap_or_default(),
            nid: info.note_id,
            fields: info.fields.into_iter().map(|(name, field)| (name, field.value)).collect(),
            tags: info.tags,
            cards: info.cards,
        })
        .collect())
}

/// The kura's decks below its root deck, each with its cards (see `cards_in_deck`).
pub fn fetch_depot_decks(
    anki: &AnkiConnect,
    depot_name: &str,
    deck_names: &[String],
) -> Result<BTreeMap<String, Vec<u64>>> {
    deck_names
        .iter()
        .filter(|deck| !depot::same_deck(deck, depot_name) && depot::contains(depot_name, deck))
        .map(|deck| Ok((deck.clone(), anki.cards_in_deck(deck)?)))
        .collect()
}
