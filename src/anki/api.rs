//! The AnkiConnect actions kurodo uses, as typed methods.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::Result;
use serde::Deserialize;
use serde_json::{Value, json};

use super::client::AnkiConnect;
use crate::kura::NoteType;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TemplateSides {
    #[serde(rename = "Front")]
    pub front: String,
    #[serde(rename = "Back")]
    pub back: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteInfo {
    pub note_id: u64,
    pub fields: HashMap<String, FieldValue>,
    pub tags: Vec<String>,
    pub cards: Vec<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FieldValue {
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardInfo {
    pub note: u64,
    pub deck_name: String,
}

/// Quotes a term for Anki's search syntax.
pub fn search_quote(term: &str) -> String {
    let escaped: String = term
        .chars()
        .flat_map(|c| match c {
            '\\' | '"' | '*' | '_' => vec!['\\', c],
            c => vec![c],
        })
        .collect();
    format!("\"{escaped}\"")
}

/// `{"Name": …, "Front": …, "Back": …}` as AnkiConnect expects templates.
pub fn template_json(name: &str, front: &str, back: &str) -> Value {
    json!({ "Name": name, "Front": front, "Back": back })
}

impl AnkiConnect {
    // -------------------------------------------------------------- reads

    pub fn version(&self) -> Result<u32> {
        self.call("version", json!({}))
    }

    pub fn model_names(&self) -> Result<Vec<String>> {
        self.call("modelNames", json!({}))
    }

    pub fn model_field_names(&self, model: &str) -> Result<Vec<String>> {
        self.call("modelFieldNames", json!({ "modelName": model }))
    }

    pub fn model_templates(&self, model: &str) -> Result<BTreeMap<String, TemplateSides>> {
        self.call("modelTemplates", json!({ "modelName": model }))
    }

    pub fn model_styling(&self, model: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Styling {
            css: String,
        }
        let styling: Styling = self.call("modelStyling", json!({ "modelName": model }))?;
        Ok(styling.css)
    }

    pub fn deck_names(&self) -> Result<Vec<String>> {
        self.call("deckNames", json!({}))
    }

    /// Notes of a note type.
    pub fn notes_of_model(&self, model: &str) -> Result<Vec<NoteInfo>> {
        let query = search_quote(&format!("note:{model}"));
        let ids: Vec<u64> = self.call("findNotes", json!({ "query": query }))?;
        match ids.is_empty() {
            true => Ok(Vec::new()),
            false => self.call("notesInfo", json!({ "notes": ids })),
        }
    }

    /// Info for each card, in order. `None` for a card Anki can't load:
    /// AnkiConnect answers `{}` for it, e.g. when its deck no longer exists.
    pub fn cards_info(&self, cards: &[u64]) -> Result<Vec<Option<CardInfo>>> {
        if cards.is_empty() {
            return Ok(Vec::new());
        }
        let infos: Vec<Value> = self.call("cardsInfo", json!({ "cards": cards }))?;
        Ok(infos.into_iter().map(|info| serde_json::from_value(info).ok()).collect())
    }

    /// Cards in a deck and its subdecks, and cards from it that are in a
    /// filtered deck for now.
    pub fn cards_in_deck(&self, deck: &str) -> Result<Vec<u64>> {
        self.call("findCards", json!({ "query": search_quote(&format!("deck:{deck}")) }))
    }

    pub fn media_names(&self) -> Result<Vec<String>> {
        self.call("getMediaFilesNames", json!({ "pattern": "*" }))
    }

    // ------------------------------------------------------------- writes

    pub fn create_model(&self, nt: &NoteType) -> Result<()> {
        let templates: Vec<Value> =
            nt.templates.iter().map(|t| template_json(&t.name, &t.front, &t.back)).collect();
        self.call::<Value>(
            "createModel",
            json!({
                "modelName": nt.name,
                "inOrderFields": nt.anki_fields(),
                "css": nt.css,
                "isCloze": false,
                "cardTemplates": templates,
            }),
        )
        .map(drop)
    }

    pub fn add_field(&self, model: &str, field: &str, index: usize) -> Result<()> {
        self.call::<Value>("modelFieldAdd", json!({ "modelName": model, "fieldName": field, "index": index }))
            .map(drop)
    }

    pub fn add_template(&self, model: &str, name: &str, front: &str, back: &str) -> Result<()> {
        let template = template_json(name, front, back);
        self.call::<Value>("modelTemplateAdd", json!({ "modelName": model, "template": template })).map(drop)
    }

    pub fn update_templates(&self, model: &str, templates: &BTreeMap<String, TemplateSides>) -> Result<()> {
        let templates: BTreeMap<&String, Value> = templates
            .iter()
            .map(|(name, sides)| (name, json!({ "Front": sides.front, "Back": sides.back })))
            .collect();
        self.call::<Value>(
            "updateModelTemplates",
            json!({ "model": { "name": model, "templates": templates } }),
        )
        .map(drop)
    }

    pub fn update_styling(&self, model: &str, css: &str) -> Result<()> {
        self.call::<Value>("updateModelStyling", json!({ "model": { "name": model, "css": css } })).map(drop)
    }

    pub fn store_media(&self, name: &str, path: &Path) -> Result<()> {
        self.call::<Value>("storeMediaFile", json!({ "filename": name, "path": path })).map(drop)
    }

    pub fn create_deck(&self, deck: &str) -> Result<()> {
        self.call::<Value>("createDeck", json!({ "deck": deck })).map(drop)
    }

    /// Adds notes; the result has the new Anki id, or `None` where adding failed.
    pub fn add_notes(&self, notes: &[Value]) -> Result<Vec<Option<u64>>> {
        self.call("addNotes", json!({ "notes": notes }))
    }

    /// Deletes decks with their subdecks. AnkiConnect insists on `cardsToo`;
    /// callers make sure the decks are empty.
    pub fn delete_decks(&self, decks: &[&str]) -> Result<()> {
        self.call::<Value>("deleteDecks", json!({ "decks": decks, "cardsToo": true })).map(drop)
    }

    pub fn delete_notes(&self, notes: &[u64]) -> Result<()> {
        self.call::<Value>("deleteNotes", json!({ "notes": notes })).map(drop)
    }

    /// Syncs Anki with AnkiWeb.
    pub fn sync_ankiweb(&self) -> Result<()> {
        self.call::<Value>("sync", json!({})).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::search_quote;

    #[test]
    fn quotes_search_terms() {
        assert_eq!(search_quote(r#"note:A "b"_*\"#), r#""note:A \"b\"\_\*\\""#);
    }
}
