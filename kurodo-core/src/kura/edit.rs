//! Changes to the kura's files, in memory. Call
//! [`Kura::save`] afterwards to write them.
//!
//! Every edit works on the KDL nodes directly, so comments and formatting
//! of untouched parts of a file stay exactly as they were.

use std::collections::HashSet;
use std::path::PathBuf;

use kdl::KdlNode;

use super::ids::{fresh_id, set_id};
use super::{DECK_EXT, DECKS_DIR, DeckFile, Kura, NoteRef, snippet};
use crate::error::{Error, Result};
use crate::kdl_ext;

impl Kura {
    pub fn taken_ids(&self) -> HashSet<String> {
        self.notes().into_iter().filter_map(|note| note.id).collect()
    }

    /// Gives every note without an id a fresh one; returns how many.
    pub fn assign_missing_ids(&mut self) -> usize {
        let mut taken = self.taken_ids();
        let missing: Vec<NoteRef> =
            self.notes().into_iter().filter(|note| note.id.is_none()).map(|note| note.at).collect();
        for at in &missing {
            let id = fresh_id(&mut taken);
            set_id(self.note_node_mut(*at), &id);
        }
        missing.len()
    }

    /// Appends a note to a deck file; returns its new id.
    pub fn add_note(&mut self, file: usize, mut note: KdlNode) -> String {
        let id = fresh_id(&mut self.taken_ids());
        set_id(&mut note, &id);
        separate_with_blank_line(&mut note);
        self.files[file].push_note(note);
        id
    }

    /// Replaces a note's content, keeping its id and the comments before it.
    /// Returns `false` (and changes nothing) if the content is the same.
    pub fn replace_note(&mut self, at: NoteRef, mut note: KdlNode) -> bool {
        let before = snippet::note_text(self.note_node(at));
        let old = self.note_node_mut(at);
        let id = kdl_ext::string_prop(old, "id").map(str::to_owned);
        if let (Some(new), Some(old)) = (note.format_mut(), old.format()) {
            new.leading = old.leading.clone();
            new.terminator = old.terminator.clone();
            new.trailing = old.trailing.clone();
        }
        if let Some(id) = id {
            set_id(&mut note, &id);
        }
        if snippet::note_text(&note) == before {
            return false;
        }
        *old = note;
        true
    }

    /// Removes a note from its deck file and returns its node.
    pub fn remove_note(&mut self, at: NoteRef) -> KdlNode {
        self.files[at.file].remove_note(at.index).expect("NoteRef points at a note")
    }

    /// Moves a note into another deck file of the same note type.
    pub fn move_note(&mut self, at: NoteRef, to: usize) -> Result<NoteRef> {
        if at.file == to {
            return Ok(at);
        }
        let (from_type, to_type) = (self.files[at.file].notetype(), self.files[to].notetype());
        if from_type != to_type {
            return Err(Error::NoteTypeMismatch {
                file: self.files[to].rel.clone(),
                holds: to_type.map(str::to_owned),
                note: from_type.map(str::to_owned),
            });
        }
        let mut note = self.remove_note(at);
        separate_with_blank_line(&mut note);
        let index = self.files[to].push_note(note);
        Ok(NoteRef { file: to, index })
    }

    /// Sets a note's own Anki deck. `None`, or the file's deck, removes the
    /// override so the note follows the file's deck.
    pub fn set_deck(&mut self, at: NoteRef, deck: Option<&str>) -> Result<()> {
        let file_deck = self.files[at.file].deck().map(str::to_owned);
        let deck = deck.filter(|deck| Some(*deck) != file_deck.as_deref());
        let note = self.note_node_mut(at);
        if let Some(block) = note.children_mut() {
            block.nodes_mut().retain(|child| kdl_ext::name(child) != "deck");
        }
        if let Some(deck) = deck {
            kdl_ext::push_child(note, kdl_ext::parse_node(&format!("deck {}", kdl_ext::quoted(deck)))?);
        }
        Ok(())
    }

    /// Adds a new, empty deck file under `decks/`; returns its index.
    pub fn create_deck_file(
        &mut self,
        path: &str,
        notetype: &str,
        deck: Option<&str>,
        tags: &[String],
    ) -> Result<usize> {
        if !self.notetypes.contains_key(notetype) {
            return Err(Error::UnknownNoteType(notetype.to_owned()));
        }
        let rel = deck_path(path)?;
        if self.root.join(&rel).exists() {
            return Err(Error::DeckFileExists(rel));
        }
        self.files.push(DeckFile::new(rel, notetype, deck, tags)?);
        Ok(self.files.len() - 1)
    }

    fn note_node_mut(&mut self, at: NoteRef) -> &mut KdlNode {
        self.files[at.file].note_mut(at.index).expect("NoteRef points at a note")
    }
}

/// `anime/frieren` → `decks/anime/frieren.kdl`
fn deck_path(path: &str) -> Result<PathBuf> {
    let path = PathBuf::from(path.trim_start_matches("./"));
    let path = match path.starts_with(DECKS_DIR) {
        true => path,
        false => PathBuf::from(DECKS_DIR).join(path),
    };
    if !path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        return Err(Error::DeckFileOutsideDecks);
    }
    let has_ext = path.extension().is_some_and(|ext| ext == DECK_EXT);
    let file_name = path.file_name().ok_or(Error::EmptyDeckFilePath)?.to_string_lossy().into_owned();
    Ok(match has_ext {
        true => path,
        false => path.with_file_name(format!("{file_name}.{DECK_EXT}")),
    })
}

/// Keeps a note's own comments but starts it after one blank line.
fn separate_with_blank_line(note: &mut KdlNode) {
    if let Some(format) = note.format_mut() {
        format.leading = format!("\n{}", format.leading.trim_start());
        format.terminator = "\n".to_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::deck_path;

    #[test]
    fn deck_paths_land_under_decks() {
        assert_eq!(deck_path("anime/frieren").unwrap().to_str(), Some("decks/anime/frieren.kdl"));
        assert_eq!(deck_path("decks/core.kdl").unwrap().to_str(), Some("decks/core.kdl"));
        assert!(deck_path("../evil").is_err());
    }
}
