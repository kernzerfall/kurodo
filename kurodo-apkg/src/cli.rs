//! Command-line interface definition.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// Anki packages (.apkg) for kurodo: start a new kura from one, or export a
/// kura as one to publish it.
///
/// To work on a kura and keep your own Anki up to date, use `kurodo`.
#[derive(Parser)]
#[command(name = "kurodo-apkg", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Create a new kura from an Anki package, once, to start from an existing deck.
    ///
    /// Writes only into a new or empty directory, outside any kura. It never
    /// reads Anki into an existing kura: from then on the kura is the source of
    /// truth, and `kurodo sync` sends it to Anki.
    Init(InitArgs),

    /// Write a kura's notes as an Anki package, e.g. to publish them.
    ///
    /// Importing a newer package updates the notes of an older one. If a
    /// release changes a note type's fields or templates, import it with
    /// "Merge note types" and "Update notes: Always".
    #[command(after_long_help = kurodo_core::query::HELP)]
    Export(ExportArgs),
}

#[derive(Args)]
pub struct InitArgs {
    /// Directory for the new kura; must not exist yet, or be empty.
    pub dir: PathBuf,
    /// The Anki package to start from, in either format
    /// (in Anki: Export, "Anki Deck Package").
    #[arg(long, value_name = "FILE")]
    pub from: PathBuf,
    /// The kura's name: its root deck in Anki.
    /// Default: the top-level deck all notes share.
    #[arg(long)]
    pub name: Option<String>,
}

#[derive(Args)]
pub struct ExportArgs {
    /// Kura to export (a directory containing kura.kdl).
    /// Default: the nearest one at or above the current directory.
    #[arg(long, value_name = "DIR", env = "KURODO_KURA")]
    pub kura: Option<PathBuf>,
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

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum PackageFormat {
    Legacy,
    Latest,
}
