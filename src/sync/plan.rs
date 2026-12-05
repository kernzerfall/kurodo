//! The list of changes a sync makes, and how they are shown.

use std::fmt;
use std::path::PathBuf;

use crate::kura::{NoteType, Template};

use super::Rendered;

#[derive(Debug, Clone)]
pub enum Change {
    CreateModel(NoteType),
    AddField {
        model: String,
        field: String,
        index: usize,
    },
    AddTemplate {
        model: String,
        template: Template,
    },
    UpdateTemplates {
        model: String,
        templates: Vec<Template>,
    },
    UpdateStyling {
        model: String,
        css: String,
    },
    StoreMedia {
        name: String,
        path: PathBuf,
    },
    CreateDeck(String),
    /// A deck of the kura that the sync leaves empty.
    DeleteDeck(String),
    AddNote(Rendered),
    UpdateNote(NoteUpdate),
    /// Anki notes whose id is gone from the kura (`--prune`).
    DeleteNotes {
        model: String,
        notes: Vec<(u64, String)>,
    },
}

/// Changes to one existing Anki note. Empty parts mean "leave as is".
#[derive(Debug, Clone, Default)]
pub struct NoteUpdate {
    pub nid: u64,
    pub label: String,
    /// The Anki note had no id and was matched by its duplicate key.
    pub adopted: bool,
    pub fields: Vec<(String, String)>,
    pub add_tags: Vec<String>,
    /// Cards to move, and the deck they go to.
    pub move_to: Option<(Vec<u64>, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// Things the sync won't fix and the user may want to know about.
    pub warnings: Vec<String>,
    /// Notes already up to date.
    pub unchanged: usize,
}

impl Plan {
    pub fn extend(&mut self, other: Plan) {
        self.changes.extend(other.changes);
        self.warnings.extend(other.warnings);
        self.unchanged += other.unchanged;
    }

    /// e.g. `2 added, 1 updated, 40 unchanged`.
    pub fn summary(&self) -> String {
        let count = |pred: fn(&Change) -> bool| self.changes.iter().filter(|c| pred(c)).count();
        let deleted: usize = self
            .changes
            .iter()
            .map(|c| match c {
                Change::DeleteNotes { notes, .. } => notes.len(),
                _ => 0,
            })
            .sum();
        let parts = [
            (count(|c| matches!(c, Change::AddNote(_))), "added"),
            (count(|c| matches!(c, Change::UpdateNote(u) if !u.adopted)), "updated"),
            (count(|c| matches!(c, Change::UpdateNote(u) if u.adopted)), "adopted"),
            (deleted, "deleted"),
            (count(|c| matches!(c, Change::DeleteDeck(_))), "empty decks deleted"),
            (count(Change::is_schema), "note type changes"),
            (count(|c| matches!(c, Change::StoreMedia { .. })), "media uploaded"),
            (self.unchanged, "unchanged"),
        ];
        let parts: Vec<String> =
            parts.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
        match parts.is_empty() {
            true => "nothing to do".to_owned(),
            false => parts.join(", "),
        }
    }
}

impl Change {
    fn is_schema(&self) -> bool {
        matches!(
            self,
            Change::CreateModel(_)
                | Change::AddField { .. }
                | Change::AddTemplate { .. }
                | Change::UpdateTemplates { .. }
                | Change::UpdateStyling { .. }
        )
    }
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Change::CreateModel(nt) => write!(f, "+ note type {}", nt.name),
            Change::AddField { model, field, .. } => write!(f, "+ field {model} › {field}"),
            Change::AddTemplate { model, template } => write!(f, "+ template {model} › {}", template.name),
            Change::UpdateTemplates { model, templates } => {
                let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
                write!(f, "~ templates {model} › {}", names.join(", "))
            }
            Change::UpdateStyling { model, .. } => write!(f, "~ styling {model}"),
            Change::StoreMedia { name, .. } => write!(f, "+ media {name}"),
            Change::CreateDeck(deck) => write!(f, "+ deck {deck}"),
            Change::DeleteDeck(deck) => write!(f, "- deck {deck} (empty)"),
            Change::AddNote(note) => write!(f, "+ note {} → {}", note.label, note.deck),
            Change::UpdateNote(update) => write!(f, "{update}"),
            Change::DeleteNotes { model, notes } => {
                let labels: Vec<&str> = notes.iter().map(|(_, label)| label.as_str()).collect();
                write!(f, "- delete {} {model} note(s): {}", notes.len(), labels.join(", "))
            }
        }
    }
}

impl fmt::Display for NoteUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verb = if self.adopted { "~ adopt" } else { "~ note" };
        let fields: Vec<&str> = self.fields.iter().map(|(name, _)| name.as_str()).collect();
        let parts = [
            (!fields.is_empty()).then(|| fields.join(", ")),
            (!self.add_tags.is_empty()).then(|| format!("+tags {}", self.add_tags.join(" "))),
            self.move_to.as_ref().map(|(_, deck)| format!("→ {deck}")),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        write!(f, "{verb} {}: {}", self.label, parts.join(" · "))
    }
}
