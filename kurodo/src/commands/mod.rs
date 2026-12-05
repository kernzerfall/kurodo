//! One module per subcommand. Each takes the opened kura and its
//! arguments, does its work through `kurodo_core`, and prints the
//! result. The TUI reuses the interactive ones (`add`, `edit`, `sync`).
//!
//! The helpers below put the library's lookups in CLI terms: paths relative
//! to the current directory, and hints naming kurodo's commands and flags.

pub mod add;
mod check;
mod decks;
pub mod edit;
mod export;
#[cfg(feature = "apkg")]
mod export_apkg;
#[cfg(feature = "apkg")]
mod init;
mod list;
mod move_notes;
mod new_deck;
mod remove;
mod show;
pub mod sync;

use std::process::ExitCode;

use anyhow::{Result, anyhow};
use kurodo_core::{Error, Kura, Note};

use crate::cli::{Cli, Command};
use crate::{locate, tui};

pub fn run(cli: Cli) -> Result<ExitCode> {
    let command = cli.command.unwrap_or(Command::Tui);
    let done = |result: Result<()>| result.map(|()| ExitCode::SUCCESS);
    // `init` makes a new kura, so it must not find (let alone open) one.
    #[cfg(feature = "apkg")]
    if let Command::Init(args) = &command {
        return done(init::run(args));
    }
    let mut kura = Kura::open(&locate::kura_root(cli.kura.as_deref())?)?;
    match command {
        Command::Sync(args) => done(sync::run(&mut kura, args)),
        Command::Check => check::run(&kura),
        Command::List(args) => done(list::run(&kura, &args)),
        Command::Show { id, html } => done(show::run(&kura, &id, html)),
        Command::Add(args) => done(add::run(&mut kura, &args)),
        Command::Edit { id } => done(edit::run(&mut kura, &id)),
        Command::Rm { ids } => done(remove::run(&mut kura, &ids)),
        Command::Mv(args) => done(move_notes::run(&mut kura, &args)),
        Command::Decks => done(decks::run_decks(&kura)),
        Command::Types => done(decks::run_types(&kura)),
        Command::NewDeck(args) => done(new_deck::run(&mut kura, &args)),
        Command::Export => done(export::run(&kura)),
        #[cfg(feature = "apkg")]
        Command::ExportApkg(args) => done(export_apkg::run(&kura, &args)),
        Command::Tui => done(tui::run(kura)),
        #[cfg(feature = "apkg")]
        Command::Init(_) => unreachable!("handled before opening a kura"),
    }
}

/// A note by id or unique id prefix.
pub fn find(kura: &Kura, id: &str) -> Result<Note> {
    kura.find(id).map_err(|err| match err {
        Error::NoSuchNote { id } => anyhow!("no note with id {id:?} (see `kurodo list`)"),
        other => other.into(),
    })
}

/// A deck file given as a path (relative to the current directory or the
/// kura) or a short name like `core` or `anime/frieren`.
pub fn resolve_file(kura: &Kura, spec: &str) -> Result<usize> {
    let cwd = std::env::current_dir().unwrap_or_default();
    match kura.file_at(&cwd.join(spec)) {
        Some(file) => Ok(file),
        None => Ok(kura.resolve_file(spec)?),
    }
}

/// The deck file `kurodo add` uses when none is given.
pub fn default_file(kura: &Kura) -> Result<usize> {
    if let Some(spec) = &kura.config.default_file {
        return resolve_file(kura, spec);
    }
    kura.default_file().map_err(|err| match err {
        Error::NoDeckFiles => anyhow!("no deck files yet; create one with `kurodo new-deck`"),
        Error::NoDefaultDeckFile => {
            anyhow!("several deck files: pick one with --file, or set default-file in kura.kdl")
        }
        other => other.into(),
    })
}

/// An error with its causes, `a: b: c`, for one-line messages.
pub fn describe_error(err: impl Into<anyhow::Error>) -> String {
    format!("{:#}", err.into())
}
