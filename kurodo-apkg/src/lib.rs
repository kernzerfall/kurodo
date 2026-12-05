//! kurodo-apkg: Anki packages (`.apkg`) for a kura, on top of
//! [`kurodo_core`]. Kept apart from the `kurodo` CLI on purpose: a package is
//! for starting a kura and, perhaps, for publishing one from CI. Keeping
//! your own Anki up to date is `kurodo sync`'s job.
//!
//! - [`build`]: the kura, or part of it, as a package people import into
//!   Anki without kurodo;
//! - [`bootstrap`]: a package as the files of a *new* kura, to start from an
//!   existing deck. It never touches an existing kura.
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
//! Two formats ([`Format`]), as Anki's own export offers them:
//!
//! - [`Format::Legacy`]: `collection.anki2` (schema 11) and a JSON media
//!   index, deflated; every Anki version since 2.1 imports it ("Support older
//!   Anki versions" in Anki's export);
//! - [`Format::Latest`]: `collection.anki21b` (schema 18) and a protobuf media
//!   index, zstd-compressed, plus a stand-in `collection.anki2` that tells
//!   older Anki versions to update; Anki 2.1.50 and later import it.
//!
//! [`bootstrap`] reads both.

mod bootstrap;
mod collection;
mod proto;
mod template;

pub use bootstrap::{BootstrapOptions, BootstrapWarning, NewKura, bootstrap};

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{self, Seek, Write};
use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, System, ZipWriter};

use kurodo_core::error::IoAction;
use kurodo_core::kura::{Kura, Note, NoteType};
use kurodo_core::sync::{Rendered, render};

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What only the caller can decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Modification time of everything in the package, in seconds since
    /// the Unix epoch. Should grow with every published version.
    pub timestamp: i64,
    pub format: Format,
}

/// The package format; see the module documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    /// Schema 11, for every Anki since 2.1.
    #[default]
    Legacy,
    /// Schema 18 and zstd, for Anki 2.1.50 and later.
    Latest,
}

/// Building, writing or reading a package failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The kura (rendering notes, reading media files, …).
    #[error(transparent)]
    Core(#[from] kurodo_core::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("building the Anki collection")]
    Sqlite(#[from] rusqlite::Error),
    #[error("writing the package")]
    Zip(#[from] zip::result::ZipError),
    /// Two different things hashed to the same Anki id. Astronomically
    /// unlikely; renaming one of them helps.
    #[error("{what} {a:?} and {b:?} would get the same Anki id")]
    IdCollision { what: &'static str, a: String, b: String },

    // Reading packages (bootstrap).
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
    format: Format,
    /// The collection: a SQLite database image (uncompressed).
    collection: Vec<u8>,
    /// [`Format::Latest`]: the stand-in legacy collection for older Anki.
    update_notice: Option<Vec<u8>>,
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

    pub fn format(&self) -> Format {
        self.format
    }

    /// Writes the package as a zip archive into `out` and returns it. Media
    /// files are read from disk one at a time; wrap files in a `BufWriter`.
    pub fn write<W: Write + Seek>(&self, out: W) -> Result<W> {
        // Fixed metadata (1980-01-01, Unix, 0644), so equal input gives equal bytes.
        let options = SimpleFileOptions::DEFAULT
            .compression_method(CompressionMethod::Deflated)
            .system(System::Unix)
            .unix_permissions(0o644);
        let mut zip = ZipWriter::new(out);
        match self.format {
            Format::Legacy => self.write_legacy(&mut zip, options)?,
            Format::Latest => self.write_latest(&mut zip, options)?,
        }
        let out = zip.finish().map_err(zip_err)?;
        log::debug!(
            "wrote {:?} package: {} notes, {} cards, {} media files",
            self.format,
            self.notes,
            self.cards,
            self.media.len()
        );
        Ok(out)
    }

    fn write_legacy<W: Write + Seek>(
        &self,
        zip: &mut ZipWriter<W>,
        options: SimpleFileOptions,
    ) -> Result<()> {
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
            let file = std::fs::File::open(path).map_err(io_err(IoAction::Reading, path))?;
            io::copy(&mut io::BufReader::new(file), zip).map_err(io_err(IoAction::Reading, path))?;
        }
        Ok(())
    }

    /// As Anki writes it: `meta`, the zstd-compressed collection, the
    /// stand-in, media files `0`, `1`, … (zstd), and the `media` index.
    fn write_latest<W: Write + Seek>(
        &self,
        zip: &mut ZipWriter<W>,
        options: SimpleFileOptions,
    ) -> Result<()> {
        let stored = options.compression_method(CompressionMethod::Stored);
        let put = |zip: &mut ZipWriter<W>, name: &str, options, bytes: &[u8]| -> Result<()> {
            zip.start_file(name, options).map_err(zip_err)?;
            Ok(zip.write_all(bytes)?)
        };
        // PackageMetadata { version: VERSION_LATEST }
        put(zip, "meta", stored, &proto::Writer::new().varint(1, 3).finish())?;
        put(zip, "collection.anki21b", stored, &zstd(&self.collection)?)?;
        put(zip, "collection.anki2", options, self.update_notice.as_deref().unwrap_or_default())?;

        let mut entries = proto::Writer::new();
        for (i, (name, path)) in self.media.iter().enumerate() {
            let data = std::fs::read(path).map_err(io_err(IoAction::Reading, path))?;
            put(zip, &i.to_string(), stored, &zstd(&data)?)?;
            // MediaEntry { name, size, sha1 }
            let entry = proto::Writer::new()
                .string(1, name)
                .varint(2, data.len() as u64)
                .bytes(3, &sha1_smol::Sha1::from(&data).digest().bytes());
            entries = entries.message(1, entry);
        }
        put(zip, "media", stored, &zstd(&entries.finish())?)
    }

    /// The package as bytes.
    pub fn to_vec(&self) -> Result<Vec<u8>> {
        Ok(self.write(io::Cursor::new(Vec::new()))?.into_inner())
    }
}

fn zip_err(err: zip::result::ZipError) -> Error {
    Error::Zip(err)
}

/// A file error, worded as `kurodo_core` words them.
fn io_err(action: IoAction, path: &std::path::Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::Core(kurodo_core::Error::Io { action, path, source })
}

/// zstd at its default level, as Anki writes packages. Single-threaded,
/// so equal input gives equal output.
fn zstd(data: &[u8]) -> Result<Vec<u8>> {
    Ok(zstd::bulk::compress(data, 0)?)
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
    let schema = match options.format {
        Format::Legacy => collection::Schema::Legacy11,
        Format::Latest => collection::Schema::Latest18,
    };
    let (collection, cards) = collection::build(&packed, options.timestamp, schema)?;
    let update_notice = match options.format {
        Format::Legacy => None,
        Format::Latest => Some(collection::update_notice(options.timestamp)?),
    };
    let media = media(kura, &packed)?;
    Ok(Package { format: options.format, collection, update_notice, media, notes: packed.len(), cards })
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

    pub fn get(&mut self, key: &str) -> Result<i64, Error> {
        let id = stable_id(key);
        match self.seen.get(&id) {
            Some(other) if other != key => {
                Err(Error::IdCollision { what: self.what, a: other.clone(), b: key.to_owned() })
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

/// The test kura in `kurodo-core`'s fixtures.
#[cfg(test)]
fn fixture_root() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kurodo-core/tests/fixtures/kura")
}

#[cfg(test)]
mod tests {
    use super::fixture_root;
    use super::*;

    fn package(kura: &Kura, timestamp: i64) -> Package {
        build(kura, &kura.notes(), &Options { timestamp, format: Format::Legacy }).unwrap()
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
        let err = build(&kura, &notes, &Options { timestamp: 0, format: Format::Legacy }).unwrap_err();
        assert!(matches!(err, Error::Core(kurodo_core::Error::NoteWithoutId { .. })), "{err:?}");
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
