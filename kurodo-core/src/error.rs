//! Errors. Every fallible function returns [`Error`] (or one of the more
//! specific types it wraps), never an opaque error.
//!
//! Messages follow the usual convention: an error's `Display` describes
//! that error alone, and what caused it is reachable through
//! [`std::error::Error::source`]. A reporter that walks the chain (e.g.
//! `anyhow`'s `{:#}`) prints `decks/core.kdl:#3: pitch pattern "LH" has …`.

use std::fmt;
use std::io;
use std::path::PathBuf;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Reading or writing a file or directory failed.
    #[error("{action} {}", path.display())]
    Io {
        action: IoAction,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// An I/O error with no particular path attached.
    #[error(transparent)]
    OtherIo(#[from] io::Error),
    /// A file is not valid KDL.
    #[error(transparent)]
    Parse(#[from] ParseError),
    /// A setting in `kura.kdl` or `notetype.kdl` is wrong.
    #[error("{at}")]
    Setting {
        at: Location,
        #[source]
        source: SettingError,
    },
    /// The kura's `name` in `kura.kdl` is not usable as a root deck.
    #[error("kura.kdl: `name`")]
    KuraName(#[source] NameError),
    /// A `notetype.kdl` is inconsistent (`origin` is its path in the kura).
    #[error("{origin}")]
    NoteTypeSpec {
        origin: String,
        #[source]
        source: SpecError,
    },
    /// A `notetype.kdl` without a `name`.
    #[error("missing `name`")]
    MissingNoteTypeName { slug: String },
    /// A note type folder path without a final component.
    #[error("note type folder has no name")]
    UnnamedNoteTypeFolder,

    /// [`crate::Kura::find`]: no note has this id or id prefix.
    #[error("no note with id {id:?}")]
    NoSuchNote { id: String },
    /// [`crate::Kura::find`]: the prefix is not unique.
    #[error("id prefix {prefix:?} matches {} notes: {}", ids.len(), ids.join(", "))]
    AmbiguousId { prefix: String, ids: Vec<String> },
    /// [`crate::Kura::resolve_file`]: nothing matches.
    #[error("no deck file {spec:?} (have: {})", display_paths(have))]
    NoSuchDeckFile { spec: String, have: Vec<PathBuf> },
    /// [`crate::Kura::default_file`]: the kura has no deck files.
    #[error("no deck files yet")]
    NoDeckFiles,
    /// [`crate::Kura::default_file`]: several deck files and no `default-file`.
    #[error("several deck files and no default-file in kura.kdl")]
    NoDefaultDeckFile,
    /// Notes only move between deck files of the same note type.
    #[error("{} holds {} notes, not {}", file.display(), holds.as_deref().unwrap_or("?"), note.as_deref().unwrap_or("?"))]
    NoteTypeMismatch { file: PathBuf, holds: Option<String>, note: Option<String> },
    #[error("unknown notetype {0:?}")]
    UnknownNoteType(String),
    #[error("{} already exists", .0.display())]
    DeckFileExists(PathBuf),
    #[error("deck file path must stay inside decks/")]
    DeckFileOutsideDecks,
    #[error("empty deck file path")]
    EmptyDeckFilePath,
    /// kurodo generated KDL that did not read back as one node (a bug, or a
    /// field name that can't be written bare).
    #[error("expected exactly one node in {text:?}")]
    GeneratedNode { text: String },
    /// Editor text that is not a valid note.
    #[error(transparent)]
    Snippet(#[from] SnippetError),

    /// A note without an id can't be synced; call
    /// [`crate::Kura::assign_missing_ids`] first.
    #[error("{location}: note has no id yet")]
    NoteWithoutId { location: String },
    /// A field could not be rendered (e.g. a pitch pattern that doesn't fit).
    #[error("{location}")]
    Field {
        location: String,
        #[source]
        source: crate::pitch::PitchError,
    },
    #[error(transparent)]
    Pitch(#[from] crate::pitch::PitchError),
    /// The kura has errors (see [`crate::Kura::issues`]), so it isn't synced.
    #[error("{} error(s) in the kura; nothing was synced", errors.len())]
    InvalidKura { errors: Vec<crate::Issue> },
    #[error(transparent)]
    Anki(#[from] crate::anki::AnkiError),
    #[cfg(feature = "apkg")]
    #[error(transparent)]
    Apkg(#[from] crate::apkg::ApkgError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoAction {
    Reading,
    Writing,
    Opening,
}

impl fmt::Display for IoAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IoAction::Reading => "reading",
            IoAction::Writing => "writing",
            IoAction::Opening => "opening",
        })
    }
}

impl Error {
    pub(crate) fn io(action: IoAction, path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        let path = path.into();
        move |source| Error::Io { action, path, source }
    }
}

fn display_paths(paths: &[PathBuf]) -> String {
    paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
}

// ------------------------------------------------------------------ KDL

/// A place in a file: `origin:line:column`, both one-based.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub origin: String,
    pub line: usize,
    pub column: usize,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.origin, self.line, self.column)
    }
}

/// Invalid KDL syntax; one diagnostic per problem the parser found.
#[derive(Debug, Clone, thiserror::Error)]
pub struct ParseError {
    /// The file (relative to the kura) or other source of the text.
    pub origin: String,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub at: Location,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.diagnostics.is_empty() {
            return write!(f, "{}: invalid KDL", self.origin);
        }
        let lines: Vec<String> =
            self.diagnostics.iter().map(|d| format!("{}: {}", d.at, d.message)).collect();
        f.write_str(&lines.join("\n"))
    }
}

/// A KDL node that doesn't have the shape kurodo expects.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NodeError {
    #[error("`{node}`: unexpected property {key}=…")]
    UnexpectedProperty { node: String, key: String },
    #[error("`{node}`: expected a string, got {value}")]
    NotAString { node: String, value: String },
    #[error("`{node}` takes exactly one string, e.g. {node} \"…\"")]
    NotOneString { node: String },
    #[error("`{node}` takes no {{ … }} block")]
    HasChildren { node: String },
    #[error("`{node}`: unexpected argument {value}")]
    UnexpectedArgument { node: String, value: String },
    #[error("`{node}`: unknown property {key}=… (known: {})", known.join(", "))]
    UnknownProperty { node: String, key: String, known: Vec<String> },
    #[error("`{key}` must be #true or #false")]
    NotABool { key: String },
}

/// One setting in `kura.kdl` or `notetype.kdl`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingError {
    #[error(transparent)]
    Node(#[from] NodeError),
    #[error("unknown setting `{name}` (known: {known})")]
    Unknown { name: String, known: &'static str },
    #[error("template {template:?}: unknown key `{key}` (known: front, back)")]
    UnknownTemplateKey { template: String, key: String },
    #[error("template {template:?}: missing `{key}`")]
    MissingTemplateKey { template: String, key: &'static str },
}

/// Why a kura name can't be a root deck.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    #[error("every kura needs a name (its root deck in Anki), e.g. name \"animine\"")]
    Empty,
    #[error("must not start or end with spaces")]
    Spaces,
    #[error("must not start or end with ::")]
    Separator,
}

/// A `notetype.kdl` that parses but doesn't make sense.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    #[error("`fields` must list at least one field")]
    NoFields,
    #[error("at least one `template` is needed")]
    NoTemplates,
    #[error("field name {0:?} is reserved")]
    ReservedField(String),
    #[error("{what} {name:?} is defined twice")]
    Duplicate { what: &'static str, name: String },
    #[error("field {0:?}: `pitch-of` and `markup` don't go together")]
    PitchWithMarkup(String),
    #[error("field {0:?}: `pitch-of` must name another field")]
    PitchOfItself(String),
    #[error("field {field:?}: `pitch-of` names unknown field {target:?}")]
    PitchOfUnknown { field: String, target: String },
    #[error("field {0:?}: `pitch-of` must name a text field, not another pitch field")]
    PitchOfPitch(String),
    #[error("`{list}` names unknown field {field:?}")]
    UnknownListField { list: &'static str, field: String },
}

/// Editor text that doesn't read back as a note.
#[derive(Debug, Clone, thiserror::Error)]
pub enum SnippetError {
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error("expected exactly one `note {{ … }}`, found {0} nodes")]
    NodeCount(usize),
    #[error("expected `note {{ … }}`, found `{0}`")]
    NotANote(String),
    /// Problems as [`crate::kura::note_problems`] lists them.
    #[error("{}", .0.join("\n"))]
    Problems(Vec<String>),
    #[error("the id can't be changed (was {was:?}, now {now:?})")]
    IdChanged { was: String, now: String },
    #[error("the note needs a {{ … }} block with its fields")]
    NoBlock,
}
