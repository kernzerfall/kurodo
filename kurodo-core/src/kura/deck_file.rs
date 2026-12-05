//! Deck files: `decks/**/*.kdl`, each holding notes of one note type.
//!
//! ```kdl
//! notetype "vocab"
//! deck "Vocab"
//! tags "lang"
//!
//! note id="9c1609a499" {
//!     Word "世界"
//!     Reading "せかい"
//! }
//! ```
//!
//! The KDL document is kept as parsed, so comments and formatting survive
//! every edit kurodo makes.

use std::path::{Path, PathBuf};

use kdl::{KdlDocument, KdlNode, KdlValue};

use super::{DECK_EXT, DECKS_DIR, files_under};
use crate::error::{Error, IoAction, Result};
use crate::kdl_ext;

/// Node name of a note.
pub const NOTE: &str = "note";
/// Node names allowed at the top of a deck file besides `note`.
pub const HEADER_NAMES: [&str; 3] = ["notetype", "deck", "tags"];

pub struct DeckFile {
    /// Path relative to the kura root, e.g. `decks/core.kdl`.
    pub rel: PathBuf,
    doc: KdlDocument,
    dirty: bool,
}

pub fn load_all(root: &Path) -> Result<Vec<DeckFile>> {
    files_under(&root.join(DECKS_DIR))?
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == DECK_EXT))
        .map(|path| {
            let rel = path.strip_prefix(root).expect("files_under yields paths below root");
            DeckFile::load(root, rel.to_path_buf())
        })
        .collect()
}

fn is_note(node: &KdlNode) -> bool {
    kdl_ext::name(node) == NOTE
}

impl DeckFile {
    pub fn load(root: &Path, rel: PathBuf) -> Result<Self> {
        let path = root.join(&rel);
        let text = std::fs::read_to_string(&path).map_err(Error::io(IoAction::Reading, &path))?;
        let doc = kdl_ext::parse_document(&text, &rel.display().to_string())?;
        Ok(Self { rel, doc, dirty: false })
    }

    /// A new, empty deck file (written on the next save).
    pub fn new(rel: PathBuf, notetype: &str, deck: Option<&str>, tags: &[String]) -> Result<Self> {
        let tags_line = match tags.is_empty() {
            true => String::new(),
            false => {
                let quoted: Vec<String> = tags.iter().map(|t| kdl_ext::quoted(t)).collect();
                format!("tags {}\n", quoted.join(" "))
            }
        };
        let deck_line = deck.map(|d| format!("deck {}\n", kdl_ext::quoted(d))).unwrap_or_default();
        let text = format!("notetype {}\n{deck_line}{tags_line}", kdl_ext::quoted(notetype));
        let doc = kdl_ext::parse_document(&text, "<new deck file>")?;
        Ok(Self { rel, doc, dirty: true })
    }

    /// Writes the file if it changed since loading; returns whether it did.
    pub fn save(&mut self, root: &Path) -> Result<bool> {
        if !self.dirty {
            return Ok(false);
        }
        let path = root.join(&self.rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, self.doc.to_string()).map_err(Error::io(IoAction::Writing, &path))?;
        log::debug!("wrote {}", path.display());
        self.dirty = false;
        Ok(true)
    }

    // ------------------------------------------------------------- header

    /// Top-level nodes that are not notes (`notetype`, `deck`, `tags`, …).
    pub fn header_nodes(&self) -> impl Iterator<Item = &KdlNode> {
        self.doc.nodes().iter().filter(|node| !is_note(node))
    }

    fn header(&self, name: &str) -> Option<&KdlNode> {
        self.header_nodes().find(|node| kdl_ext::name(node) == name)
    }

    pub fn notetype(&self) -> Option<&str> {
        self.header("notetype")?.get(0)?.as_string()
    }

    /// Default Anki deck for the file's notes.
    pub fn deck(&self) -> Option<&str> {
        self.header("deck")?.get(0)?.as_string()
    }

    /// Tags for every note in the file.
    pub fn tags(&self) -> Vec<String> {
        self.header("tags")
            .map(|node| {
                node.entries()
                    .iter()
                    .filter_map(|entry| entry.value().as_string().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    // -------------------------------------------------------------- notes
    // Notes are addressed by their index among the file's `note` nodes.

    pub fn notes(&self) -> impl Iterator<Item = &KdlNode> {
        self.doc.nodes().iter().filter(|node| is_note(node))
    }

    pub fn note(&self, index: usize) -> Option<&KdlNode> {
        self.notes().nth(index)
    }

    pub fn note_count(&self) -> usize {
        self.notes().count()
    }

    /// Position of the `index`-th note among all top-level nodes.
    fn position(&self, index: usize) -> Option<usize> {
        let mut positions = self.doc.nodes().iter().enumerate().filter(|(_, node)| is_note(node));
        positions.nth(index).map(|(position, _)| position)
    }

    pub fn note_mut(&mut self, index: usize) -> Option<&mut KdlNode> {
        let position = self.position(index)?;
        self.dirty = true;
        self.doc.nodes_mut().get_mut(position)
    }

    /// Appends a note; returns its index.
    pub fn push_note(&mut self, note: KdlNode) -> usize {
        kdl_ext::end_last_line(&mut self.doc);
        self.doc.nodes_mut().push(note);
        self.dirty = true;
        self.note_count() - 1
    }

    pub fn remove_note(&mut self, index: usize) -> Option<KdlNode> {
        let position = self.position(index)?;
        self.dirty = true;
        Some(self.doc.nodes_mut().remove(position))
    }
}

/// The first argument of `node` as a string, if it is one.
pub fn first_string(node: &KdlNode) -> Option<&str> {
    node.get(0).and_then(KdlValue::as_string)
}
