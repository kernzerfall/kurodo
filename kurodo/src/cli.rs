//! Command-line interface definition. Behaviour lives in [`crate::commands`].

use std::path::PathBuf;

use clap::{ArgGroup, Args, Parser, Subcommand};

/// Anki depot manager: notes, note types and styling as plain KDL files in a kura,
/// managed here and synced to Anki. Built-in ruby (furigana) markup.
///
/// Without a command, opens the interactive browser.
#[derive(Parser)]
#[command(name = "kurodo", version, about)]
pub struct Cli {
    /// Kura to use (a directory containing kura.kdl).
    /// Default: the nearest one at or above the current directory.
    #[arg(long, global = true, value_name = "DIR", env = "KURODO_KURA")]
    pub kura: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Push note types, notes and media into a running Anki (via AnkiConnect).
    Sync(SyncArgs),

    /// Validate the kura without talking to Anki.
    Check,

    /// List notes, optionally filtered by a search query (see `kurodo help list`).
    #[command(visible_aliases = ["ls", "search"])]
    List(ListArgs),

    /// Print one note as it appears in its deck file.
    Show {
        /// Note id (a unique prefix is enough).
        id: String,
        /// Print the fields rendered to HTML, as sent to Anki.
        #[arg(long)]
        html: bool,
    },

    /// Add a note. Opens $EDITOR unless fields are given as FIELD=VALUE.
    Add(AddArgs),

    /// Edit a note in $EDITOR.
    Edit {
        /// Note id (a unique prefix is enough).
        id: String,
    },

    /// Remove notes from their deck files. Anki keeps its copy until `sync --prune`.
    #[command(visible_alias = "remove")]
    Rm {
        /// Note ids (unique prefixes are enough).
        #[arg(required = true)]
        ids: Vec<String>,
    },

    /// Move notes to another deck file and/or give them their own Anki deck.
    Mv(MoveArgs),

    /// List deck files.
    Decks,

    /// List note types.
    Types,

    /// Create a new, empty deck file.
    NewDeck(NewDeckArgs),

    /// Print all notes as JSON, with fields rendered to the HTML sent to Anki.
    Export,

    /// Write notes as an Anki package (.apkg), e.g. to publish a kura.
    /// To keep your own Anki up to date, use `sync` instead.
    ///
    /// Importing a newer package updates the notes of an older one. If a
    /// release changes a note type's fields or templates, import it with
    /// "Merge note types" and "Update notes: Always".
    #[cfg(feature = "apkg")]
    ExportApkg(ExportApkgArgs),

    /// Interactive browser (also the default when no command is given).
    Tui,

    /// Create a new kura from an Anki package, once, to start from an existing deck.
    ///
    /// Writes only into a new or empty directory, outside any kura. It never
    /// reads Anki into an existing kura: from then on the kura is the source of
    /// truth, and `sync` sends it to Anki.
    #[cfg(feature = "apkg")]
    Init(InitArgs),
}

#[derive(Args, Clone, Copy, Default)]
pub struct SyncArgs {
    /// Only show what would change.
    #[arg(short = 'n', long)]
    pub dry_run: bool,
    /// Also delete notes from Anki whose id no longer appears in the kura.
    #[arg(long)]
    pub prune: bool,
    /// Afterwards sync Anki with AnkiWeb.
    #[arg(long)]
    pub ankiweb: bool,
}

#[derive(Args)]
#[command(after_long_help = kurodo_core::query::HELP)]
pub struct ListArgs {
    /// Search terms; a note must match all of them.
    pub query: Vec<String>,
    /// Also show file, note type and Anki deck.
    #[arg(short, long)]
    pub long: bool,
    /// Print only ids, one per line (e.g. for `kurodo rm $(kurodo ls --ids tag:old)`).
    #[arg(long, conflicts_with = "long")]
    pub ids: bool,
}

#[derive(Args)]
pub struct AddArgs {
    /// Deck file to add to, e.g. `core` or `decks/anime/frieren.kdl`.
    /// Default: `default-file` from kura.kdl, or the only deck file.
    #[arg(short, long)]
    pub file: Option<String>,
    /// Deck for this note (relative to the kura), if different from the file's deck.
    #[arg(long)]
    pub deck: Option<String>,
    /// Extra tag for this note (repeatable).
    #[arg(short = 't', long = "tag")]
    pub tags: Vec<String>,
    /// Add even if a note with the same main field (the first `dupe-key`
    /// field, e.g. Word) already exists, without asking.
    #[arg(long)]
    pub force: bool,
    /// Field values, e.g. `Word=魔法 Reading=まほう`. Field names are case-insensitive.
    #[arg(value_name = "FIELD=VALUE")]
    pub fields: Vec<String>,
}

#[derive(Args)]
#[command(group(ArgGroup::new("target").required(true).multiple(true).args(["to", "deck", "file_deck"])))]
pub struct MoveArgs {
    /// Note ids (unique prefixes are enough).
    #[arg(required = true)]
    pub ids: Vec<String>,
    /// Deck file to move the notes into (same note type).
    #[arg(short, long)]
    pub to: Option<String>,
    /// Give the notes their own deck (relative to the kura), overriding the file's deck.
    #[arg(long, conflicts_with = "file_deck")]
    pub deck: Option<String>,
    /// Drop the notes' own deck so they use the file's deck again.
    #[arg(long)]
    pub file_deck: bool,
}

#[derive(Args)]
pub struct NewDeckArgs {
    /// Path of the new file, e.g. `anime/frieren` (placed under decks/, `.kdl` is added).
    pub path: String,
    /// Deck for the file's notes, relative to the kura: `Anime::Frieren` → `<kura name>::Anime::Frieren`.
    /// Default: the kura's root deck.
    #[arg(long)]
    pub deck: Option<String>,
    /// Note type (folder name under notetypes/). Optional when there is only one.
    #[arg(long)]
    pub notetype: Option<String>,
    /// Tag for every note in the file (repeatable).
    #[arg(short = 't', long = "tag")]
    pub tags: Vec<String>,
}

#[cfg(feature = "apkg")]
#[derive(Args)]
#[command(after_long_help = kurodo_core::query::HELP)]
pub struct ExportApkgArgs {
    /// File to write, e.g. `my-kura.apkg`.
    pub output: PathBuf,
    /// Export only notes matching these search terms (see `kurodo help list`). Default: all.
    pub query: Vec<String>,
    /// Modification time of everything in the package, in seconds since 1970.
    /// Importing a package updates notes only from an older one, so this must
    /// grow from release to release. Equal input and timestamp give a
    /// byte-identical package.
    /// Default: the time of the last git commit that touched the kura.
    #[arg(long, value_name = "SECONDS", env = "SOURCE_DATE_EPOCH")]
    pub timestamp: Option<i64>,
    /// Package format: `legacy` imports into every Anki since 2.1 (what Anki's
    /// "Support older Anki versions" writes); `latest` is Anki's current
    /// format (zstd-compressed), for Anki 2.1.50 and later.
    #[arg(long, value_enum, default_value_t = PackageFormat::Legacy)]
    pub format: PackageFormat,
}

#[cfg(feature = "apkg")]
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum PackageFormat {
    Legacy,
    Latest,
}

#[cfg(feature = "apkg")]
#[derive(Args)]
pub struct InitArgs {
    /// Directory for the new kura; must not exist yet, or be empty.
    pub dir: PathBuf,
    /// The Anki package to start from, in either format
    /// (in Anki: Export, "Anki Deck Package").
    #[arg(long, value_name = "FILE", required = true)]
    pub from_apkg: PathBuf,
    /// The kura's name: its root deck in Anki.
    /// Default: the top-level deck all notes share.
    #[arg(long)]
    pub name: Option<String>,
}
