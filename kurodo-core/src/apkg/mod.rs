//! Anki packages (`.apkg`): the kura, or part of it, as a file people import
//! into Anki without kurodo. Meant for kura repositories that publish their
//! decks; people who keep a kura themselves use [`crate::sync`].
//!
//! The one way back is [`bootstrap`]: a package as the files of a *new*
//! kura, to start from an existing deck. It never touches an existing kura.
//!
//! [`build`] makes a [`Package`] in memory; [`Package::write`] streams it as a
//! zip into any writer the caller provides. Nothing touches the file system
//! except reading media files.
//!
//! **Deterministic.** The same notes and [`Options`] give the same bytes:
//!
//! - a note's Anki `guid` is its kurodo id, so importing a newer package
//!   updates the notes of an older one instead of duplicating them;
//! - note type, deck, note and card ids are derived from names and kurodo
//!   ids ([`stable_id`]);
//! - every modification time is [`Options::timestamp`]. Anki updates an
//!   existing note only when the package's copy is newer, so a newer
//!   package needs a later timestamp (e.g. the commit time of the kura).
//!
//! Fields are rendered exactly as `sync` sends them, including the hidden
//! `ID` field. Media files are included when an exported field, template or
//! stylesheet names them.
//!
//! What an import can't do: delete notes or decks the package no longer has.
//! And when a release changes a note type's fields or templates, Anki by
//! default copies the note type and skips the notes; importing with "Merge
//! note types" *and* "Update notes: Always" updates them in place (merging
//! touches the existing notes, so "if newer" no longer sees the package as
//! newer). Checked against Anki 26.09.
//!
//! The package uses Anki's legacy collection format (`collection.anki2`,
//! schema 11), which every Anki version since 2.1 imports.

mod bootstrap;
mod collection;
mod template;

pub use bootstrap::{BootstrapOptions, BootstrapWarning, NewKura, bootstrap};

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{self, Seek, Write};
use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, System, ZipWriter};

use crate::error::{Error, IoAction, Result};
use crate::kura::{Kura, Note, NoteType};
use crate::sync::{Rendered, render};

/// What only the caller can decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Modification time of everything in the package, in seconds since
    /// the Unix epoch. Should grow with every published version.
    pub timestamp: i64,
}

/// Building or writing a package failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ApkgError {
    #[error("building the Anki collection")]
    Sqlite(#[from] rusqlite::Error),
    #[error("writing the package")]
    Zip(#[from] zip::result::ZipError),
    /// Two different things hashed to the same Anki id. Astronomically
    /// unlikely; renaming one of them helps.
    #[error("{what} {a:?} and {b:?} would get the same Anki id")]
    IdCollision { what: &'static str, a: String, b: String },

    // Reading packages (bootstrap).
    /// Anki's newer package format, which only newer Anki reads.
    #[error(
        "this package uses Anki's newer format (collection.anki21b), which kurodo can't read; \
         export it again with \"Support older Anki versions\" checked. If it isn't yours \
         (e.g. a shared deck), import it into Anki first, ideally in a spare profile, then export it with that option checked"
    )]
    NewFormat,
    #[error("not an Anki package: it holds no collection")]
    NoCollection,
    #[error("malformed Anki package: {0}")]
    Malformed(String),
    /// Cloze note types aren't supported by kurodo.
    #[error("note type {notetype:?} is a cloze note type, which kurodo doesn't support")]
    Cloze { notetype: String },
    #[error("note type {notetype:?} has a field {field:?}, a name kurodo reserves; rename it in Anki first")]
    ReservedField { notetype: String, field: String },
    /// The notes are spread over several top-level decks; a kura has one root.
    #[error("the notes are in several top-level decks ({}), but a kura has one root deck", roots.join(", "))]
    NoCommonDeck { roots: Vec<String> },
}

/// An Anki package, ready to [`write`](Package::write).
#[derive(Debug, Clone)]
pub struct Package {
    /// `collection.anki2`: a SQLite database image.
    collection: Vec<u8>,
    /// Media files: name in Anki, path on disk. Sorted by name.
    media: Vec<(String, PathBuf)>,
    notes: usize,
    cards: usize,
}

impl Package {
    pub fn note_count(&self) -> usize {
        self.notes
    }

    pub fn card_count(&self) -> usize {
        self.cards
    }

    /// Names of the media files the package carries, sorted.
    pub fn media_names(&self) -> impl Iterator<Item = &str> {
        self.media.iter().map(|(name, _)| name.as_str())
    }

    /// Writes the package as a zip archive into `out` and returns it. Media
    /// files are streamed from disk; wrap files in a `BufWriter`.
    pub fn write<W: Write + Seek>(&self, out: W) -> Result<W> {
        let zip_err = |err: zip::result::ZipError| Error::Apkg(err.into());
        // Fixed metadata (1980-01-01, Unix, 0644), so equal input gives equal bytes.
        let options = SimpleFileOptions::DEFAULT
            .compression_method(CompressionMethod::Deflated)
            .system(System::Unix)
            .unix_permissions(0o644);
        let mut zip = ZipWriter::new(out);

        zip.start_file("collection.anki2", options).map_err(zip_err)?;
        zip.write_all(&self.collection)?;

        let index: serde_json::Map<String, serde_json::Value> = self
            .media
            .iter()
            .enumerate()
            .map(|(i, (name, _))| (i.to_string(), name.as_str().into()))
            .collect();
        zip.start_file("media", options).map_err(zip_err)?;
        zip.write_all(serde_json::to_string(&index).expect("a JSON object").as_bytes())?;

        for (i, (_, path)) in self.media.iter().enumerate() {
            // Already compressed formats would barely shrink; store them as is.
            let method = match is_compressed(path) {
                true => CompressionMethod::Stored,
                false => CompressionMethod::Deflated,
            };
            zip.start_file(i.to_string(), options.compression_method(method)).map_err(zip_err)?;
            let file = std::fs::File::open(path).map_err(Error::io(IoAction::Reading, path))?;
            io::copy(&mut io::BufReader::new(file), &mut zip).map_err(Error::io(IoAction::Reading, path))?;
        }
        let out = zip.finish().map_err(zip_err)?;
        log::debug!(
            "wrote package: {} notes, {} cards, {} media files",
            self.notes,
            self.cards,
            self.media.len()
        );
        Ok(out)
    }

    /// The package as bytes.
    pub fn to_vec(&self) -> Result<Vec<u8>> {
        Ok(self.write(io::Cursor::new(Vec::new()))?.into_inner())
    }
}

fn is_compressed(path: &std::path::Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "avif"
            | "mp3"
            | "ogg"
            | "opus"
            | "m4a"
            | "aac"
            | "mp4"
            | "webm"
    )
}

/// One note as it goes into the package.
pub(crate) struct PackedNote<'a> {
    pub rendered: Rendered,
    pub notetype: &'a NoteType,
}

/// Builds a package of `notes` (e.g. all of [`Kura::notes`], or those a
/// query matched), with their note types, decks and media. Every note needs
/// an id ([`Kura::assign_missing_ids`]); a note without one fails the build,
/// since its Anki identity would change with every package.
pub fn build(kura: &Kura, notes: &[Note], options: &Options) -> Result<Package> {
    let packed: Vec<PackedNote> = notes
        .iter()
        .map(|note| {
            let notetype = kura.notetype(note);
            Ok(PackedNote { rendered: render(notetype, note)?, notetype })
        })
        .collect::<Result<_>>()?;
    let (collection, cards) = collection::build(&packed, options)?;
    let media = media(kura, &packed)?;
    Ok(Package { collection, media, notes: packed.len(), cards })
}

static MEDIA_REF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"src="([^"]+)"|\[sound:([^\]]+)\]"#).expect("media regex"));

/// The kura's media files that exported fields, templates or CSS name.
/// Like `sync`, files are known to Anki by their name alone.
fn media(kura: &Kura, notes: &[PackedNote]) -> Result<Vec<(String, PathBuf)>> {
    let in_fields: HashSet<&str> = notes
        .iter()
        .flat_map(|n| &n.rendered.fields)
        .flat_map(|(_, html)| MEDIA_REF.captures_iter(html))
        .filter_map(|cap| cap.get(1).or(cap.get(2)).map(|m| m.as_str()))
        .collect();
    let notetypes: BTreeMap<&str, &NoteType> =
        notes.iter().map(|n| (n.notetype.slug.as_str(), n.notetype)).collect();
    let styling: String = notetypes
        .values()
        .flat_map(|nt| {
            [nt.css.as_str()].into_iter().chain(nt.templates.iter().flat_map(|t| [&*t.front, &*t.back]))
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut found = BTreeMap::new();
    for path in kura.media_files()? {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        if in_fields.contains(name.as_str()) || styling.contains(&name) {
            // Two files of the same name in different folders: the first wins, as in sync.
            found.entry(name).or_insert(path);
        }
    }
    Ok(found.into_iter().collect())
}

/// A stable Anki id for `key`: 52 bits of its SHA-1, offset to stay clear of
/// small ids (the default deck is 1) and within JavaScript's safe integers.
pub fn stable_id(key: &str) -> i64 {
    let digest = sha1_smol::Sha1::from(key).digest().bytes();
    let bits = u64::from_be_bytes(digest[..8].try_into().expect("8 bytes"));
    ((bits & ((1 << 52) - 1)) | (1 << 52)) as i64
}

/// Hands out ids, failing on the (unlikely) collision of two keys.
pub(crate) struct Ids {
    what: &'static str,
    seen: BTreeMap<i64, String>,
}

impl Ids {
    pub fn new(what: &'static str) -> Self {
        Self { what, seen: BTreeMap::new() }
    }

    pub fn get(&mut self, key: &str) -> Result<i64, ApkgError> {
        let id = stable_id(key);
        match self.seen.get(&id) {
            Some(other) if other != key => {
                Err(ApkgError::IdCollision { what: self.what, a: other.clone(), b: key.to_owned() })
            }
            _ => {
                self.seen.insert(id, key.to_owned());
                Ok(id)
            }
        }
    }
}

/// Every deck a note goes to, plus their parents (`a::b` → `a`, `a::b`).
pub(crate) fn decks_with_parents<'a>(decks: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    decks
        .flat_map(|deck| {
            let parts: Vec<&str> = deck.split("::").collect();
            (1..=parts.len()).map(move |n| parts[..n].join("::")).collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kura::fixture_root;

    fn package(kura: &Kura, timestamp: i64) -> Package {
        build(kura, &kura.notes(), &Options { timestamp }).unwrap()
    }

    #[test]
    fn packages_are_deterministic() {
        let kura = Kura::open(&fixture_root()).unwrap();
        let a = package(&kura, 1_700_000_000).to_vec().unwrap();
        let b = package(&Kura::open(&fixture_root()).unwrap(), 1_700_000_000).to_vec().unwrap();
        assert_eq!(a, b);
        assert_ne!(
            a,
            package(&kura, 1_700_000_001).to_vec().unwrap(),
            "the timestamp is part of the package"
        );
    }

    #[test]
    fn package_holds_notes_cards_and_collection() {
        let kura = Kura::open(&fixture_root()).unwrap();
        let package = package(&kura, 1_700_000_000);
        assert_eq!(package.note_count(), 6);
        assert!(package.card_count() >= 6);

        let bytes = package.to_vec().unwrap();
        let mut zip = zip::ZipArchive::new(io::Cursor::new(bytes)).unwrap();
        let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        assert_eq!(names, ["collection.anki2", "media"]);
        let mut index = String::new();
        io::Read::read_to_string(&mut zip.by_name("media").unwrap(), &mut index).unwrap();
        assert_eq!(index, "{}");
    }

    #[test]
    fn notes_need_ids() {
        let kura = Kura::open(&fixture_root()).unwrap();
        let mut notes = kura.notes();
        notes[0].id = None;
        let err = build(&kura, &notes, &Options { timestamp: 0 }).unwrap_err();
        assert!(matches!(err, Error::NoteWithoutId { .. }), "{err:?}");
    }

    #[test]
    fn ids_are_stable_and_large() {
        assert_eq!(stable_id("kurodo:deck:x"), stable_id("kurodo:deck:x"));
        assert_ne!(stable_id("kurodo:deck:x"), stable_id("kurodo:deck:y"));
        assert!(stable_id("") >= 1 << 52 && stable_id("") < 1 << 53);
    }

    #[test]
    fn parents_of_decks_are_listed() {
        let decks = decks_with_parents(["a::b::c", "a::d"].into_iter());
        assert_eq!(decks.into_iter().collect::<Vec<_>>(), ["a", "a::b", "a::b::c", "a::d"]);
    }
}
