//! Bootstrapping: turning an Anki package into the files of a **new** kura,
//! once, to start from an existing deck. It is not the reverse of sync:
//! nothing here reads or changes an existing kura. The result is an
//! in-memory [`NewKura`] that the caller writes into an empty directory;
//! from then on the kura is the source of truth and changes flow only
//! kura → Anki.
//!
//! The same package and [`BootstrapOptions`] give the same files:
//!
//! - a note keeps the kurodo id from its `ID` field (packages made by
//!   [`super::build`]); otherwise its id is derived from its Anki guid;
//! - notes are ordered by their Anki id (creation time);
//! - one deck file per deck and note type; tags every note of a file shares
//!   move to the file's `tags` line;
//! - field HTML is kept, with `<br>` written as a line break (sync turns it
//!   back into `<br>`) and no field uses kurodo's markup.
//!
//! Both package formats are read: legacy (`collection.anki2` or
//! `collection.anki21`, schema 11, JSON media index) and Anki's current one
//! (`collection.anki21b`, zstd-compressed schema 18, protobuf media index,
//! zstd-compressed media).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::Connection;
use serde::Deserialize;
use zip::ZipArchive;

use super::{ApkgError, proto};
use crate::error::Result;
use crate::kdl_ext::{self, INDENT};
use crate::kura::{CONFIG_FILE, DECK_EXT, DECKS_DIR, ID_FIELD, MEDIA_DIR, NOTETYPES_DIR, depot};

#[derive(Debug, Clone, Default)]
pub struct BootstrapOptions {
    /// The kura's name (its root deck). Default: the one top-level deck all
    /// notes share. Decks below it keep their place; with a different name,
    /// the package's decks move below the new root.
    pub name: Option<String>,
    /// Where the package came from, for a comment in `kura.kdl`.
    pub source: Option<String>,
}

/// Something the bootstrap did that the user should know about.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BootstrapWarning {
    /// Notes whose cards were in several decks; each goes to the deck of its
    /// first card, and the next sync moves the other cards there.
    SplitNotes { count: usize },
    /// A media file whose name isn't a plain file name; left out.
    UnsafeMediaName { name: String },
    /// A media file the package lists but doesn't contain.
    MissingMedia { name: String },
    /// Several notes carried the same kurodo id; all but the first got a
    /// new one.
    DuplicateIds { count: usize },
}

impl fmt::Display for BootstrapWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BootstrapWarning::SplitNotes { count } => write!(
                f,
                "{count} note(s) had cards in several decks; each now follows the deck of its first card"
            ),
            BootstrapWarning::UnsafeMediaName { name } => {
                write!(f, "left out media file {name:?}: not a plain file name")
            }
            BootstrapWarning::MissingMedia { name } => {
                write!(f, "media file {name:?} is listed but not in the package")
            }
            BootstrapWarning::DuplicateIds { count } => {
                write!(f, "{count} note(s) repeated another note's kurodo id and got a new one")
            }
        }
    }
}

/// A kura made from a package, not yet on disk.
pub struct NewKura<R> {
    /// The kura's name: its root deck in Anki.
    pub name: String,
    /// Text files (`kura.kdl`, note types, deck files), by path relative to
    /// the new kura's directory.
    pub files: BTreeMap<PathBuf, String>,
    pub notes: usize,
    pub notetypes: usize,
    pub warnings: Vec<BootstrapWarning>,
    /// Media file name → zip entry.
    media: BTreeMap<String, String>,
    /// Whether media entries are zstd-compressed (the current format).
    media_compressed: bool,
    archive: ZipArchive<R>,
}

impl<R: Read + Seek> NewKura<R> {
    /// Names of the media files, to be placed in `media/`.
    pub fn media_names(&self) -> impl Iterator<Item = &str> {
        self.media.keys().map(String::as_str)
    }

    /// The path of a media file relative to the new kura.
    pub fn media_path(name: &str) -> PathBuf {
        Path::new(MEDIA_DIR).join(name)
    }

    /// Copies one media file out of the package into `out`.
    pub fn copy_media(&mut self, name: &str, out: &mut impl Write) -> Result<u64> {
        let entry =
            self.media.get(name).ok_or_else(|| ApkgError::Malformed(format!("no media file {name:?}")))?;
        let mut file = self.archive.by_name(entry).map_err(ApkgError::from)?;
        match self.media_compressed {
            false => Ok(std::io::copy(&mut file, out)?),
            true => {
                let mut counted = CountingWriter { inner: out, count: 0 };
                zstd::stream::copy_decode(&mut file, &mut counted)
                    .map_err(|err| ApkgError::Malformed(format!("media file {name:?}: {err}")))?;
                Ok(counted.count)
            }
        }
    }
}

struct CountingWriter<'a, W> {
    inner: &'a mut W,
    count: u64,
}

impl<W: Write> Write for CountingWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.count += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

// ------------------------------------------------------------------ reading

#[derive(Deserialize)]
struct Model {
    name: String,
    #[serde(rename = "type", default)]
    kind: i64,
    flds: Vec<Named>,
    tmpls: Vec<TemplateJson>,
    #[serde(default)]
    css: String,
}

#[derive(Deserialize)]
struct Named {
    name: String,
    #[serde(default)]
    ord: i64,
}

#[derive(Deserialize)]
struct TemplateJson {
    name: String,
    #[serde(default)]
    ord: i64,
    qfmt: String,
    afmt: String,
}

struct AnkiNote {
    guid: String,
    mid: i64,
    tags: Vec<String>,
    fields: Vec<String>,
    /// Decks of its cards, by card ordinal.
    decks: Vec<String>,
}

/// Reads an Anki package and lays it out as a new kura.
pub fn bootstrap<R: Read + Seek>(package: R, options: &BootstrapOptions) -> Result<NewKura<R>> {
    let mut archive = ZipArchive::new(package).map_err(ApkgError::from)?;
    let names: HashSet<String> =
        archive.file_names().filter_map(|name| Some(name.ok()?.into_owned())).collect();
    // The current format; its collection.anki2 is only a stand-in for old Anki.
    let latest = names.contains("collection.anki21b");
    let entry = ["collection.anki21b", "collection.anki21", "collection.anki2"]
        .into_iter()
        .find(|name| names.contains(*name))
        .ok_or(ApkgError::NoCollection)?;
    let mut image = Vec::new();
    {
        let mut file = archive.by_name(entry).map_err(ApkgError::from)?;
        match latest {
            false => file.read_to_end(&mut image).map(drop)?,
            true => zstd::stream::copy_decode(&mut file, &mut image)
                .map_err(|err| ApkgError::Malformed(format!("{entry}: {err}")))?,
        }
    }

    let mut db = Connection::open_in_memory().map_err(ApkgError::from)?;
    // Schema 18 declares Anki's case-insensitive collation on names.
    db.create_collation("unicase", |a, b| unicase::UniCase::new(a).cmp(&unicase::UniCase::new(b)))
        .map_err(ApkgError::from)?;
    // Anki saves collections in WAL mode, which a database in memory can't
    // use: mark the image as rollback-journal (header bytes 18 and 19).
    if image.len() > 19 && image.starts_with(b"SQLite format 3\0") {
        image[18] = 1;
        image[19] = 1;
    }
    let size = image.len();
    db.deserialize_read_exact(rusqlite::MAIN_DB, &image[..], size, true).map_err(ApkgError::from)?;
    let schema_18: bool = db
        .query_row("SELECT count(*) > 0 FROM sqlite_master WHERE name = 'notetypes'", [], |r| r.get(0))
        .map_err(ApkgError::from)?;
    let (models, decks) = match schema_18 {
        false => read_col(&db)?,
        true => read_tables(&db)?,
    };
    let notes = read_notes(&db, &decks)?;
    if notes.is_empty() {
        return Err(ApkgError::Malformed("the package has no notes".into()).into());
    }

    let media_index = match latest {
        false => read_media_index(&mut archive)?,
        true => read_media_entries(&mut archive)?,
    };
    let mut warnings = Vec::new();
    let mut media = BTreeMap::new();
    for (entry, name) in media_index {
        if !is_plain_file_name(&name) {
            warnings.push(BootstrapWarning::UnsafeMediaName { name });
        } else if !names.contains(&entry) {
            warnings.push(BootstrapWarning::MissingMedia { name });
        } else {
            media.insert(name, entry);
        }
    }

    let layout = Layout::new(&models, notes, options, &mut warnings)?;
    Ok(NewKura {
        name: layout.name.clone(),
        notes: layout.note_count,
        notetypes: layout.notetypes.len(),
        files: layout.files(options),
        warnings,
        media,
        media_compressed: latest,
        archive,
    })
}

fn malformed(what: &str) -> impl Fn(serde_json::Error) -> ApkgError + '_ {
    move |err| ApkgError::Malformed(format!("{what}: {err}"))
}

fn read_col(db: &Connection) -> Result<(BTreeMap<i64, Model>, BTreeMap<i64, String>)> {
    let (models, decks): (String, String) = db
        .query_row("SELECT models, decks FROM col", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(ApkgError::from)?;
    let models: BTreeMap<String, Model> = serde_json::from_str(&models).map_err(malformed("note types"))?;
    let decks: BTreeMap<String, Named> = serde_json::from_str(&decks).map_err(malformed("decks"))?;
    let key = |id: &str| id.parse::<i64>().map_err(|_| ApkgError::Malformed(format!("id {id:?}")));
    let models = models.into_iter().map(|(id, m)| Ok((key(&id)?, m))).collect::<Result<_, ApkgError>>()?;
    let decks = decks.into_iter().map(|(id, d)| Ok((key(&id)?, d.name))).collect::<Result<_, ApkgError>>()?;
    Ok((models, decks))
}

/// Schema 18: note types, fields and templates in their own tables with
/// protobuf settings; deck names with `\x1f` between their parts.
fn read_tables(db: &Connection) -> Result<(BTreeMap<i64, Model>, BTreeMap<i64, String>)> {
    let sql = ApkgError::from;
    let mut models = BTreeMap::new();
    let mut stmt = db.prepare("SELECT id, name, config FROM notetypes").map_err(sql)?;
    let rows =
        stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?)));
    for row in rows.map_err(sql)? {
        let (id, name, config) = row.map_err(sql)?;
        // Notetype.Config { kind = 1, css = 3 }
        let config = proto::fields(&config)?;
        let css = proto::string(&config, 3)?.to_owned();
        let kind = proto::varint(&config, 1) as i64;
        models.insert(id, Model { name, kind, flds: Vec::new(), tmpls: Vec::new(), css });
    }

    let mut stmt = db.prepare("SELECT ntid, ord, name FROM fields ORDER BY ntid, ord").map_err(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)));
    for row in rows.map_err(sql)? {
        let (ntid, ord, name) = row.map_err(sql)?;
        if let Some(model) = models.get_mut(&ntid) {
            model.flds.push(Named { name, ord });
        }
    }

    let mut stmt =
        db.prepare("SELECT ntid, ord, name, config FROM templates ORDER BY ntid, ord").map_err(sql)?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Vec<u8>>(3)?))
    });
    for row in rows.map_err(sql)? {
        let (ntid, ord, name, config) = row.map_err(sql)?;
        // Template.Config { q_format = 1, a_format = 2 }
        let config = proto::fields(&config)?;
        if let Some(model) = models.get_mut(&ntid) {
            let (qfmt, afmt) = (proto::string(&config, 1)?.to_owned(), proto::string(&config, 2)?.to_owned());
            model.tmpls.push(TemplateJson { name, ord, qfmt, afmt });
        }
    }

    let mut decks = BTreeMap::new();
    let mut stmt = db.prepare("SELECT id, name FROM decks").map_err(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)));
    for row in rows.map_err(sql)? {
        let (id, name) = row.map_err(sql)?;
        decks.insert(id, name.replace('\x1f', "::"));
    }
    Ok((models, decks))
}

fn read_notes(db: &Connection, decks: &BTreeMap<i64, String>) -> Result<Vec<AnkiNote>> {
    let mut card_decks: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    let mut cards = db.prepare("SELECT nid, did FROM cards ORDER BY nid, ord").map_err(ApkgError::from)?;
    let rows =
        cards.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).map_err(ApkgError::from)?;
    for row in rows {
        let (nid, did) = row.map_err(ApkgError::from)?;
        let deck = decks.get(&did).cloned().unwrap_or_else(|| "Default".to_owned());
        card_decks.entry(nid).or_default().push(deck);
    }

    let mut stmt =
        db.prepare("SELECT id, guid, mid, tags, flds FROM notes ORDER BY id").map_err(ApkgError::from)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .map_err(ApkgError::from)?;
    let mut notes = Vec::new();
    for row in rows {
        let (nid, guid, mid, tags, flds) = row.map_err(ApkgError::from)?;
        notes.push(AnkiNote {
            guid,
            mid,
            tags: tags.split_whitespace().map(str::to_owned).collect(),
            fields: flds.split('\x1f').map(str::to_owned).collect(),
            decks: card_decks.remove(&nid).unwrap_or_else(|| vec!["Default".to_owned()]),
        });
    }
    Ok(notes)
}

/// `media`: `{"0": "file.jpg", …}`, zip entry → file name.
fn read_media_index<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<Vec<(String, String)>> {
    let mut text = String::new();
    match archive.by_name("media") {
        Ok(mut file) => file.read_to_string(&mut text)?,
        Err(zip::result::ZipError::FileNotFound) => return Ok(Vec::new()),
        Err(err) => return Err(ApkgError::from(err).into()),
    };
    let index: BTreeMap<String, String> = serde_json::from_str(&text).map_err(malformed("media index"))?;
    Ok(index.into_iter().collect())
}

/// `media` in the current format: zstd-compressed `MediaEntries`, whose
/// n-th entry is zip entry `n` (or its `legacy_zip_filename`, field 255).
fn read_media_entries<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<Vec<(String, String)>> {
    let mut packed = Vec::new();
    match archive.by_name("media") {
        Ok(mut file) => file.read_to_end(&mut packed)?,
        Err(zip::result::ZipError::FileNotFound) => return Ok(Vec::new()),
        Err(err) => return Err(ApkgError::from(err).into()),
    };
    let mut index = Vec::new();
    zstd::stream::copy_decode(&packed[..], &mut index)
        .map_err(|err| ApkgError::Malformed(format!("media index: {err}")))?;
    let entries = proto::fields(&index)?.into_iter().filter_map(|(number, value)| match (number, value) {
        (1, proto::Value::Bytes(entry)) => Some(entry),
        _ => None,
    });
    let mut found = Vec::new();
    for (n, entry) in entries.enumerate() {
        let entry = proto::fields(entry)?;
        let zip_name = match entry.iter().any(|(number, _)| *number == 255) {
            true => proto::varint(&entry, 255).to_string(),
            false => n.to_string(),
        };
        found.push((zip_name, proto::string(&entry, 1)?.to_owned()));
    }
    Ok(found)
}

fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && Path::new(name).components().count() == 1
}

// ------------------------------------------------------------------ layout

struct NoteTypeOut<'a> {
    slug: String,
    model: &'a Model,
    /// Field names in order, without kurodo's `ID` field.
    fields: Vec<String>,
    /// Position of the `ID` field in the note, if the note type has one.
    id_field: Option<usize>,
    /// Template name → file stem.
    template_files: Vec<String>,
}

struct NoteOut {
    id: String,
    notetype: usize,
    /// Relative deck (below the kura's root), `None` for the root itself.
    deck: Option<String>,
    tags: Vec<String>,
    fields: Vec<(String, String)>,
}

struct Layout<'a> {
    name: String,
    notetypes: Vec<NoteTypeOut<'a>>,
    /// Deck file path → notes.
    deck_files: BTreeMap<PathBuf, Vec<NoteOut>>,
    note_count: usize,
}

const ID_LEN: usize = 10;

fn is_kurodo_id(id: &str) -> bool {
    id.len() == ID_LEN && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A kurodo id derived from an Anki guid (and a counter, should it clash).
fn derived_id(guid: &str, attempt: usize) -> String {
    let key = match attempt {
        0 => format!("kurodo:guid:{guid}"),
        n => format!("kurodo:guid:{guid}:{n}"),
    };
    sha1_smol::Sha1::from(key).digest().to_string()[..ID_LEN].to_owned()
}

/// `My Deck (2)` → `my-deck-2`; anything but letters and digits becomes `-`.
fn slug(text: &str, fallback: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match c.is_alphanumeric() {
            true => out.push(c),
            false if !out.ends_with('-') => out.push('-'),
            false => {}
        }
    }
    let out = out.trim_matches('-');
    match out.is_empty() {
        true => fallback.to_owned(),
        false => out.to_owned(),
    }
}

/// `taken` gets `base`, or `base-2`, `base-3`, … if it is taken.
fn unique(base: String, taken: &mut HashSet<String>) -> String {
    let mut candidate = base.clone();
    let mut n = 2;
    while !taken.insert(candidate.to_lowercase()) {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    candidate
}

static BR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>").expect("br regex"));

/// Anki field HTML → field source text. Literal newlines are whitespace in
/// HTML, so they become spaces; `<br>` becomes a line break.
fn field_text(html: &str) -> String {
    let html = html.replace("\r\n", " ").replace(['\n', '\r'], " ");
    BR.replace_all(&html, "\n").into_owned()
}

impl<'a> Layout<'a> {
    fn new(
        models: &'a BTreeMap<i64, Model>,
        notes: Vec<AnkiNote>,
        options: &BootstrapOptions,
        warnings: &mut Vec<BootstrapWarning>,
    ) -> Result<Self> {
        // Note types, in order of first use.
        let mut used: Vec<i64> = Vec::new();
        for note in &notes {
            if !models.contains_key(&note.mid) {
                return Err(
                    ApkgError::Malformed(format!("a note uses unknown note type {}", note.mid)).into()
                );
            }
            if !used.contains(&note.mid) {
                used.push(note.mid);
            }
        }
        let mut slugs = HashSet::new();
        let notetypes: Vec<NoteTypeOut> = used
            .iter()
            .map(|mid| notetype_out(&models[mid], &mut slugs))
            .collect::<Result<_, ApkgError>>()?;
        let index_of: BTreeMap<i64, usize> = used.iter().enumerate().map(|(i, mid)| (*mid, i)).collect();

        let name = kura_name(&notes, options)?;
        let split =
            notes.iter().filter(|n| n.decks.iter().any(|d| !depot::same_deck(d, &n.decks[0]))).count();
        if split > 0 {
            warnings.push(BootstrapWarning::SplitNotes { count: split });
        }

        // Ids: the kurodo id a package carries, else one derived from the guid.
        let mut taken: HashSet<String> = HashSet::new();
        let mut repeated = 0;
        let mut out_notes = Vec::new();
        for note in notes {
            let nt = &notetypes[index_of[&note.mid]];
            let carried = nt.id_field.and_then(|i| note.fields.get(i)).filter(|id| is_kurodo_id(id));
            let id = match carried {
                Some(id) if taken.insert(id.clone()) => id.clone(),
                carried => {
                    repeated += usize::from(carried.is_some());
                    (0..)
                        .map(|n| derived_id(&note.guid, n))
                        .find(|id| taken.insert(id.clone()))
                        .expect("a free id")
                }
            };
            let values =
                note.fields.iter().enumerate().filter(|(i, _)| Some(*i) != nt.id_field).map(|(_, v)| v);
            let fields = nt.fields.iter().cloned().zip(values.map(|v| field_text(v))).collect();
            out_notes.push(NoteOut {
                id,
                notetype: index_of[&note.mid],
                deck: relative_deck(&name, &note.decks[0]),
                tags: note.tags,
                fields,
            });
        }
        if repeated > 0 {
            warnings.push(BootstrapWarning::DuplicateIds { count: repeated });
        }

        // One deck file per (deck, note type); the note type joins the name
        // only where a deck has several.
        let mut groups: BTreeMap<(String, usize), (Option<String>, Vec<NoteOut>)> = BTreeMap::new();
        for note in out_notes {
            let key = (note.deck.as_deref().unwrap_or("").to_lowercase(), note.notetype);
            groups.entry(key).or_insert_with(|| (note.deck.clone(), Vec::new())).1.push(note);
        }
        let types_per_deck = groups.keys().fold(BTreeMap::<String, usize>::new(), |mut counts, (deck, _)| {
            *counts.entry(deck.clone()).or_default() += 1;
            counts
        });
        let mut deck_files: BTreeMap<PathBuf, Vec<NoteOut>> = BTreeMap::new();
        let mut paths = HashSet::new();
        let mut note_count = 0;
        for ((deck_key, nt), (deck, notes)) in groups {
            let mut stem: Vec<String> = match &deck {
                Some(deck) => deck.split("::").map(|part| slug(part, "deck")).collect(),
                None => vec![slug(&name, "main")],
            };
            if types_per_deck[&deck_key] > 1 {
                let last = stem.pop().expect("a deck name");
                stem.push(format!("{last}-{}", notetypes[nt].slug));
            }
            let stem = unique(stem.join("/"), &mut paths);
            note_count += notes.len();
            deck_files.insert(PathBuf::from(DECKS_DIR).join(format!("{stem}.{DECK_EXT}")), notes);
        }
        Ok(Self { name, notetypes, deck_files, note_count })
    }

    fn files(&self, options: &BootstrapOptions) -> BTreeMap<PathBuf, String> {
        let mut files = BTreeMap::new();
        let from = options.source.as_deref().map(|s| format!(" from {s}")).unwrap_or_default();
        files.insert(
            PathBuf::from(CONFIG_FILE),
            format!(
                "// Bootstrapped{from} by `kurodo init`. This kura is now the source of truth:\n\
                 // changes go kura → Anki, never back.\n\
                 name {}\n",
                kdl_ext::quoted(&self.name)
            ),
        );
        for nt in &self.notetypes {
            let dir = PathBuf::from(NOTETYPES_DIR).join(&nt.slug);
            files.insert(dir.join("notetype.kdl"), notetype_kdl(nt));
            files.insert(dir.join("style.css"), nt.model.css.clone());
            for (template, stem) in sorted_templates(nt.model).into_iter().zip(&nt.template_files) {
                files.insert(dir.join(format!("{stem}.front.html")), template.qfmt.clone());
                files.insert(dir.join(format!("{stem}.back.html")), template.afmt.clone());
            }
        }
        for (path, notes) in &self.deck_files {
            files.insert(path.clone(), deck_file_kdl(&self.notetypes[notes[0].notetype], notes));
        }
        files
    }
}

fn sorted_templates(model: &Model) -> Vec<&TemplateJson> {
    let mut templates: Vec<&TemplateJson> = model.tmpls.iter().collect();
    templates.sort_by_key(|t| t.ord);
    templates
}

fn notetype_out<'a>(model: &'a Model, slugs: &mut HashSet<String>) -> Result<NoteTypeOut<'a>, ApkgError> {
    if model.kind != 0 {
        return Err(ApkgError::Cloze { notetype: model.name.clone() });
    }
    let mut flds: Vec<&Named> = model.flds.iter().collect();
    flds.sort_by_key(|f| f.ord);
    let id_field = flds.iter().position(|f| f.name == ID_FIELD);
    let fields: Vec<String> = flds.iter().filter(|f| f.name != ID_FIELD).map(|f| f.name.clone()).collect();
    if let Some(reserved) =
        fields.iter().find(|f| crate::kura::notetype::RESERVED_NAMES.contains(&f.to_lowercase().as_str()))
    {
        return Err(ApkgError::ReservedField { notetype: model.name.clone(), field: reserved.clone() });
    }
    if fields.is_empty() || model.tmpls.is_empty() {
        return Err(ApkgError::Malformed(format!(
            "note type {:?} has no fields or no templates",
            model.name
        )));
    }
    let mut stems = HashSet::new();
    let template_files =
        sorted_templates(model).iter().map(|t| unique(slug(&t.name, "card"), &mut stems)).collect();
    Ok(NoteTypeOut {
        slug: unique(slug(&model.name, "notetype"), slugs),
        model,
        fields,
        id_field,
        template_files,
    })
}

/// The kura's root deck: the given name, or the one top-level deck all
/// notes share.
fn kura_name(notes: &[AnkiNote], options: &BootstrapOptions) -> Result<String> {
    if let Some(name) = &options.name {
        depot::validate_name(name).map_err(crate::error::Error::KuraName)?;
        return Ok(name.clone());
    }
    let mut roots: BTreeMap<String, String> = BTreeMap::new();
    for note in notes {
        let root = note.decks[0].split("::").next().unwrap_or_default();
        roots.entry(root.to_lowercase()).or_insert_with(|| root.to_owned());
    }
    match roots.len() {
        1 => Ok(roots.into_values().next().expect("one root")),
        _ => Err(ApkgError::NoCommonDeck { roots: roots.into_values().collect() }.into()),
    }
}

/// An Anki deck relative to the kura's root deck; decks outside it move below it.
fn relative_deck(root: &str, deck: &str) -> Option<String> {
    if depot::same_deck(root, deck) {
        return None;
    }
    match depot::at_or_below(root, deck) {
        true => Some(deck[root.len() + 2..].to_owned()),
        false => Some(deck.to_owned()),
    }
}

fn notetype_kdl(nt: &NoteTypeOut) -> String {
    let fields: String = nt.fields.iter().map(|f| format!("{INDENT}{}\n", kdl_ext::identifier(f))).collect();
    let templates: String = sorted_templates(nt.model)
        .into_iter()
        .zip(&nt.template_files)
        .map(|(t, stem)| {
            format!(
                "\ntemplate {} {{\n{INDENT}front {}\n{INDENT}back {}\n}}\n",
                kdl_ext::quoted(&t.name),
                kdl_ext::quoted(&format!("{stem}.front.html")),
                kdl_ext::quoted(&format!("{stem}.back.html")),
            )
        })
        .collect();
    format!(
        "name {}\n\nfields {{\n{fields}}}\ncss \"style.css\"\n{templates}",
        kdl_ext::quoted(&nt.model.name)
    )
}

fn deck_file_kdl(nt: &NoteTypeOut, notes: &[NoteOut]) -> String {
    // Tags every note has go on the file's `tags` line.
    let shared: Vec<&String> = notes[0]
        .tags
        .iter()
        .filter(|tag| notes.iter().all(|n| n.tags.contains(tag)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let quote_all = |tags: &[&String]| tags.iter().map(|t| kdl_ext::quoted(t)).collect::<Vec<_>>().join(" ");
    let mut out = format!("notetype {}\n", kdl_ext::quoted(&nt.slug));
    if let Some(deck) = &notes[0].deck {
        out += &format!("deck {}\n", kdl_ext::quoted(deck));
    }
    if !shared.is_empty() {
        out += &format!("tags {}\n", quote_all(&shared));
    }
    for note in notes {
        out += &format!("\nnote id={} {{\n", kdl_ext::quoted(&note.id));
        for (name, value) in note.fields.iter().filter(|(_, v)| !v.trim().is_empty()) {
            out += &format!("{INDENT}{} {}\n", kdl_ext::identifier(name), kdl_ext::literal(value, 1));
        }
        let own: Vec<&String> = note.tags.iter().filter(|t| !shared.contains(t)).collect();
        if !own.is_empty() {
            out += &format!("{INDENT}tags {}\n", quote_all(&own));
        }
        out += "}\n";
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::Kura;
    use crate::kura::fixture_root;

    fn exported(format: super::super::Format) -> Vec<u8> {
        let kura = Kura::open(&fixture_root()).unwrap();
        let options = super::super::Options { timestamp: 1_700_000_000, format };
        super::super::build(&kura, &kura.notes(), &options).unwrap().to_vec().unwrap()
    }

    fn write(new: &mut NewKura<Cursor<Vec<u8>>>, dir: &Path) {
        for (path, text) in &new.files {
            std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            std::fs::write(dir.join(path), text).unwrap();
        }
    }

    #[test]
    fn a_kurodo_package_bootstraps_an_equivalent_kura() {
        let mut files = Vec::new();
        for format in [super::super::Format::Legacy, super::super::Format::Latest] {
            let bytes = exported(format);
            let mut new = bootstrap(Cursor::new(bytes.clone()), &BootstrapOptions::default()).unwrap();
            assert_eq!((new.name.as_str(), new.notes, new.notetypes), ("kurodo-test", 6, 2), "{format:?}");
            assert!(new.warnings.is_empty(), "{:?}", new.warnings);

            let dir =
                std::env::temp_dir().join(format!("kurodo-bootstrap-{}-{format:?}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            write(&mut new, &dir);
            let kura = Kura::open(&dir).unwrap();
            let original = Kura::open(&fixture_root()).unwrap();
            assert!(kura.issues().is_empty(), "{:?}", kura.issues());

            // Same notes, same ids, same decks and tags, and the same rendering.
            for note in original.notes() {
                let copy = kura.find(note.id.as_deref().unwrap()).unwrap();
                assert_eq!(
                    (&copy.anki_deck, &copy.tags),
                    (&note.anki_deck, &note.tags),
                    "{}",
                    note.location()
                );
                let render = |k: &Kura, n: &crate::Note| crate::sync::render(k.notetype(n), n).unwrap();
                let (a, b) = (render(&original, &note), render(&kura, &copy));
                assert_eq!(a.fields, b.fields, "{}", note.location());
                assert_eq!(a.model, b.model);
            }
            std::fs::remove_dir_all(&dir).unwrap();

            // Deterministic.
            let again = bootstrap(Cursor::new(bytes), &BootstrapOptions::default()).unwrap();
            assert_eq!(again.files, new.files);
            files.push(new.files);
        }
        assert_eq!(files[0], files[1], "both formats give the same kura");
    }

    #[test]
    fn reads_collections_saved_in_wal_mode() {
        // Anki's own packages carry WAL collections; ours don't, so mark one.
        let mut original = ZipArchive::new(Cursor::new(exported(super::super::Format::Legacy))).unwrap();
        let mut repacked = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..original.len() {
            let mut entry = original.by_index(i).unwrap();
            let name = entry.name().unwrap().into_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if name == "collection.anki2" {
                (bytes[18], bytes[19]) = (2, 2);
            }
            repacked.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            repacked.write_all(&bytes).unwrap();
        }
        let bytes = repacked.finish().unwrap().into_inner();
        assert_eq!(bootstrap(Cursor::new(bytes), &BootstrapOptions::default()).unwrap().notes, 6);
    }

    #[test]
    fn another_name_nests_the_decks() {
        let options = BootstrapOptions { name: Some("Mine".into()), source: Some("x.apkg".into()) };
        let new = bootstrap(Cursor::new(exported(super::super::Format::Latest)), &options).unwrap();
        let more = &new.files[Path::new("decks/kurodo-test/vocab/more.kdl")];
        assert!(more.contains("deck \"kurodo-test::Vocab::More\""), "{more}");
        assert!(new.files[Path::new(CONFIG_FILE)].contains("from x.apkg"));
    }

    #[test]
    fn field_html_becomes_source_text() {
        assert_eq!(field_text("a<br>b<BR />c\nd"), "a\nb\nc d");
        assert_eq!(slug("My Deck (2)", "x"), "my-deck-2");
        assert_eq!(slug("日本語", "x"), "日本語");
        assert_eq!(slug("!!", "x"), "x");
        assert!(is_kurodo_id(&derived_id("abc", 0)));
        assert!(!is_plain_file_name("../x") && !is_plain_file_name("a/b") && is_plain_file_name("a.png"));
        assert_eq!(relative_deck("Root", "root::A::B").as_deref(), Some("A::B"));
        assert_eq!(relative_deck("Root", "Other::A").as_deref(), Some("Other::A"));
        assert_eq!(relative_deck("Root", "ROOT"), None);
    }
}
