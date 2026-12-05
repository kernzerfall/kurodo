//! The kura (蔵, "storehouse"): the directory holding card content, note
//! types and media, marked by a `kura.kdl` file. [`Kura::open`] takes the
//! kura's directory; finding it (e.g. walking up from `$PWD`) is the
//! caller's job.
//!
//! ```text
//! <kura>/
//!   kura.kdl               marker + settings
//!   decks/**/*.kdl         notes, one note type per file
//!   notetypes/<slug>/      notetype.kdl, HTML templates, CSS
//!   media/                 images and audio referenced from fields
//! ```
//!
//! Reading is split from writing: [`Kura::notes`] gives resolved,
//! read-only [`Note`] values; the methods in `edit.rs` change the KDL
//! documents in memory, and [`Kura::save`] writes changed files.

mod config;
mod deck_file;
pub mod depot;
mod edit;
mod ids;
pub mod issues;
mod note;
pub mod notetype;
pub mod snippet;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::error::{Error, IoAction, Result};

pub use config::{Config, FILE_NAME as CONFIG_FILE};
pub use deck_file::DeckFile;
pub use issues::{Issue, Severity, note_problems};
pub use note::{Note, NoteRef};
pub use notetype::{ID_FIELD, NoteType, Template};

pub const DECKS_DIR: &str = "decks";
pub const NOTETYPES_DIR: &str = "notetypes";
pub const MEDIA_DIR: &str = "media";
pub const DECK_EXT: &str = "kdl";

pub struct Kura {
    /// Absolute, canonical path of the kura directory.
    pub root: PathBuf,
    pub config: Config,
    /// Note types by slug (folder name under `notetypes/`).
    pub notetypes: BTreeMap<String, NoteType>,
    pub files: Vec<DeckFile>,
}

impl Kura {
    /// Opens the kura in directory `root` (the one holding `kura.kdl`).
    pub fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize().map_err(Error::io(IoAction::Opening, root))?;
        let kura = Self {
            config: Config::load(&root)?,
            notetypes: notetype::load_all(&root.join(NOTETYPES_DIR))?,
            files: deck_file::load_all(&root)?,
            root,
        };
        log::debug!(
            "opened kura {:?} at {}: {} note type(s), {} deck file(s)",
            kura.config.name,
            kura.root.display(),
            kura.notetypes.len(),
            kura.files.len()
        );
        Ok(kura)
    }

    /// Re-reads everything from disk, discarding unsaved changes.
    pub fn reload(&mut self) -> Result<()> {
        *self = Self::open(&self.root)?;
        Ok(())
    }

    /// Writes every changed deck file; returns their paths.
    pub fn save(&mut self) -> Result<Vec<PathBuf>> {
        let mut saved = Vec::new();
        for file in &mut self.files {
            if file.save(&self.root)? {
                saved.push(file.rel.clone());
            }
        }
        Ok(saved)
    }

    // ------------------------------------------------------------ reading

    /// Every note of every deck file whose note type is known, in file order.
    pub fn notes(&self) -> Vec<Note> {
        (0..self.files.len()).flat_map(|file| self.notes_in(file)).collect()
    }

    pub fn notes_in(&self, file: usize) -> Vec<Note> {
        let deck_file = &self.files[file];
        let Some(nt) = self.notetype_of_file(file) else {
            return Vec::new();
        };
        deck_file
            .notes()
            .enumerate()
            .map(|(index, node)| Note::read(NoteRef { file, index }, deck_file, nt, node, &self.config.name))
            .collect()
    }

    pub fn note(&self, at: NoteRef) -> Option<Note> {
        self.notes_in(at.file).into_iter().nth(at.index)
    }

    /// The KDL node of a note.
    pub fn note_node(&self, at: NoteRef) -> &kdl::KdlNode {
        self.files[at.file].note(at.index).expect("NoteRef points at a note")
    }

    pub fn notetype_of_file(&self, file: usize) -> Option<&NoteType> {
        self.files[file].notetype().and_then(|slug| self.notetypes.get(slug))
    }

    /// The note type of a note read from this kura.
    pub fn notetype(&self, note: &Note) -> &NoteType {
        &self.notetypes[&note.notetype]
    }

    /// Finds a note by id or unique id prefix.
    pub fn find(&self, id: &str) -> Result<Note> {
        let mut hits: Vec<Note> = self
            .notes()
            .into_iter()
            .filter(|note| note.id.as_deref().is_some_and(|nid| nid.starts_with(id)))
            .collect();
        if let Some(exact) = hits.iter().position(|note| note.id.as_deref() == Some(id)) {
            return Ok(hits.swap_remove(exact));
        }
        match hits.len() {
            0 => Err(Error::NoSuchNote { id: id.to_owned() }),
            1 => Ok(hits.remove(0)),
            _ => Err(Error::AmbiguousId {
                prefix: id.to_owned(),
                ids: hits.iter().filter_map(|n| n.id.clone()).collect(),
            }),
        }
    }

    /// Notes (of any note type) whose main field has the same plain text as
    /// `value`, e.g. every note for the word 世界. Markup is ignored, so
    /// `[世界|せかい]` matches `世界`.
    pub fn notes_with_main_value(&self, value: &str) -> Vec<Note> {
        let plain = |text: &str| crate::markup::to_plain(text).trim().to_owned();
        let wanted = plain(value);
        if wanted.is_empty() {
            return Vec::new();
        }
        self.notes()
            .into_iter()
            .filter(|note| plain(note.field(self.notetype(note).main_field())) == wanted)
            .collect()
    }

    /// The deck file at `path` (absolute, or relative to the process's
    /// working directory), also tried with the `.kdl` extension added.
    pub fn file_at(&self, path: &Path) -> Option<usize> {
        [path.to_path_buf(), path.with_extension(DECK_EXT)]
            .into_iter()
            .filter_map(|path| path.canonicalize().ok())
            .filter_map(|path| path.strip_prefix(&self.root).ok().map(Path::to_path_buf))
            .find_map(|rel| self.files.iter().position(|file| file.rel == rel))
    }

    /// Resolves a deck file given as a path relative to the kura or its
    /// `decks/` directory, or a short name like `core` or `anime/frieren`.
    /// (To accept paths relative to some other directory, try
    /// [`Kura::file_at`] first.)
    pub fn resolve_file(&self, spec: &str) -> Result<usize> {
        let found = [self.root.join(spec), self.root.join(DECKS_DIR).join(spec)]
            .iter()
            .find_map(|path| self.file_at(path));
        // Fall back to the bare file name, e.g. `frieren` for decks/anime/frieren.kdl.
        let by_name = || {
            let stem = Path::new(spec).with_extension("");
            let mut hits = self
                .files
                .iter()
                .enumerate()
                .filter(|(_, file)| file.rel.with_extension("").ends_with(&stem));
            match (hits.next(), hits.next()) {
                (Some((index, _)), None) => Some(index),
                _ => None,
            }
        };
        found.or_else(by_name).ok_or_else(|| Error::NoSuchDeckFile {
            spec: spec.to_owned(),
            have: self.files.iter().map(|f| f.rel.clone()).collect(),
        })
    }

    /// The deck file to add notes to when none is named: `default-file`
    /// from `kura.kdl`, or the only deck file.
    pub fn default_file(&self) -> Result<usize> {
        match (&self.config.default_file, self.files.len()) {
            (Some(spec), _) => self.resolve_file(spec),
            (None, 1) => Ok(0),
            (None, 0) => Err(Error::NoDeckFiles),
            (None, _) => Err(Error::NoDefaultDeckFile),
        }
    }

    /// Media files (recursively, without dotfiles), sorted.
    pub fn media_files(&self) -> Result<Vec<PathBuf>> {
        files_under(&self.root.join(MEDIA_DIR))
    }

    /// Problems in the kura: errors block `sync`, warnings don't.
    pub fn issues(&self) -> Vec<Issue> {
        issues::check(self)
    }
}

/// All regular files below `dir` (recursively), sorted, skipping dotfiles.
/// A missing directory counts as empty.
pub(crate) fn files_under(dir: &Path) -> Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(Error::io(IoAction::Reading, dir))? {
        let path = entry?.path();
        let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
        match (hidden, path.is_dir()) {
            (true, _) => {}
            (false, true) => found.extend(files_under(&path)?),
            (false, false) => found.push(path),
        }
    }
    found.sort();
    Ok(found)
}

/// The test kura in `tests/fixtures/kura`.
#[cfg(test)]
pub(crate) fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kura")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Kura {
        Kura::open(&fixture_root()).unwrap()
    }

    #[test]
    fn fixture_kura_is_valid() {
        let kura = fixture();
        let issues = kura.issues();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(kura.notes().len(), 6);
        assert_eq!(kura.notetypes["vocab"].summary, ["Word", "Reading", "Meaning"]);
    }

    #[test]
    fn finds_notes_and_files_by_short_names() {
        let kura = fixture();
        let world = kura.find("9c16").unwrap();
        assert_eq!(world.field("Word"), "世界");
        assert_eq!(world.deck.as_deref(), Some("Vocab"));
        assert_eq!(world.anki_deck, "kurodo-test::Vocab");
        assert!(kura.find("zzz").is_err());
        let more = kura.resolve_file("more").unwrap();
        assert_eq!(kura.files[more].rel, Path::new("decks/nested/more.kdl"));
        assert_eq!(kura.files[kura.default_file().unwrap()].rel, Path::new("decks/sample.kdl"));
    }

    #[test]
    fn mixes_note_types_in_one_kura() {
        let kura = fixture();
        assert_eq!(kura.notetypes.len(), 2);
        let sentence = kura.find("5e47e2ce01").unwrap();
        assert_eq!(sentence.notetype, "sentence-v1");
        assert_eq!(sentence.anki_deck, "kurodo-test::Sentences");

        let rendered = crate::sync::render(kura.notetype(&sentence), &sentence).unwrap();
        assert!(kura.file_at(&fixture_root().join("decks/sentences")).is_some());
        assert_eq!(rendered.model, "kurodo test sentence v1");
        assert_eq!(
            rendered.field("Sentence"),
            Some(r#"<ruby>雪<rt>ゆき</rt></ruby>に<b class="hl">触れた</b>。"#)
        );
        assert!(kura.notetypes.values().all(|nt| nt.css.contains("shared by both")));

        let matches =
            |q: &str| kura.notes().iter().filter(|n| crate::query::Query::parse(q).matches(n)).count();
        assert_eq!(matches("触れ"), 2, "search spans note types");
        assert_eq!(matches("触れ type:sentence"), 1);
    }

    #[test]
    fn notes_only_move_between_files_of_the_same_type() {
        let mut kura = fixture();
        let vocab = kura.find("9c16").unwrap();
        let sentences = kura.resolve_file("sentences").unwrap();
        let err = kura.move_note(vocab.at, sentences).unwrap_err();
        assert!(err.to_string().contains("holds sentence-v1 notes"), "{err}");
    }

    #[test]
    fn note_types_need_distinct_anki_names() {
        let mut kura = fixture();
        let name = kura.notetypes["vocab"].name.clone();
        kura.notetypes.get_mut("sentence-v1").unwrap().name = name;
        assert!(kura.issues().iter().any(|i| i.is_error() && i.message.contains("same Anki name")));
    }

    #[test]
    fn finds_existing_notes_by_main_field() {
        let kura = fixture();
        assert_eq!(kura.notetypes["vocab"].main_field(), "Word");
        let ids = |value: &str| -> Vec<String> {
            kura.notes_with_main_value(value).into_iter().filter_map(|n| n.id).collect()
        };
        assert_eq!(ids("世界"), ["9c1609a499"]);
        assert_eq!(ids(" [世界|せかい] "), ["9c1609a499"], "markup and spaces are ignored");
        assert!(ids("世").is_empty(), "whole values only");
        assert!(ids("").is_empty());
    }
}
