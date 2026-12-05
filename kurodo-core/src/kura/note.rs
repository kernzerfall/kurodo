//! A note as read from a deck file, with the file's defaults applied.

use std::path::PathBuf;

use kdl::KdlNode;

use super::deck_file::{DeckFile, first_string};
use super::depot;
use super::notetype::NoteType;
use crate::{kdl_ext, markup};

/// Where a note lives: deck file index and note index within that file.
/// Only valid until the kura is next edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteRef {
    pub file: usize,
    pub index: usize,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub at: NoteRef,
    /// Deck file, relative to the kura root.
    pub file: PathBuf,
    /// Note type slug.
    pub notetype: String,
    /// `None` until the note is first synced (or added through kurodo).
    pub id: Option<String>,
    /// The note's own `deck`, else the file's; relative to the kura.
    pub deck: Option<String>,
    /// Where the note's cards go in Anki: `deck` below the kura's root deck.
    pub anki_deck: String,
    /// The file's tags followed by the note's own.
    pub tags: Vec<String>,
    /// Source text of every field of the note type, in note type order;
    /// empty for fields the note leaves out.
    pub fields: Vec<(String, String)>,
}

impl Note {
    pub(super) fn read(at: NoteRef, file: &DeckFile, nt: &NoteType, node: &KdlNode, depot: &str) -> Self {
        let children = kdl_ext::children(node);
        let child = |name: &str| children.iter().find(|c| kdl_ext::name(c) == name);
        let string_of = |name: &str| child(name).and_then(first_string);

        let own_tags = child("tags")
            .into_iter()
            .flat_map(|tags| tags.entries().iter().filter_map(|e| e.value().as_string().map(str::to_owned)));

        Self {
            at,
            file: file.rel.clone(),
            notetype: nt.slug.clone(),
            id: kdl_ext::string_prop(node, "id").map(str::to_owned),
            deck: string_of("deck").or(file.deck()).map(str::to_owned),
            anki_deck: depot::anki_deck(depot, string_of("deck").or(file.deck())),
            tags: file.tags().into_iter().chain(own_tags).collect(),
            fields: nt
                .field_names()
                .map(|name| (name.to_owned(), string_of(name).unwrap_or_default().to_owned()))
                .collect(),
        }
    }

    pub fn field(&self, name: &str) -> &str {
        self.fields.iter().find(|(n, _)| n == name).map_or("", |(_, v)| v.as_str())
    }

    /// `decks/core.kdl:#3`, for messages.
    pub fn location(&self) -> String {
        format!("{}:#{}", self.file.display(), self.at.index + 1)
    }

    /// Plain-text values of the note type's summary fields.
    pub fn summary(&self, nt: &NoteType) -> Vec<String> {
        nt.summary.iter().map(|f| markup::to_plain(self.field(f))).collect()
    }

    /// A short human label like `世界`, falling back to the location.
    pub fn title(&self, nt: &NoteType) -> String {
        self.summary(nt).into_iter().find(|s| !s.trim().is_empty()).unwrap_or_else(|| self.location())
    }
}
