//! kurodo: an Anki depot manager. Notes, note types and styling live as plain
//! KDL files in a *kura*; kurodo manages them and syncs them to Anki.
//!
//! The kura on disk (deck files, note types, media) is the source of
//! truth for note content and card styling. `kurodo sync` pushes it into a
//! running Anki through the AnkiConnect add-on; scheduling and review history
//! stay in Anki and are never touched.
//!
//! Module map:
//!
//! - [`kura`]: reading, validating and editing the files on disk
//! - [`markup`]: the `[base|ruby]` / `<<…>>` mini-language inside fields
//! - [`pitch`]: L/H pitch patterns drawn as a graph over a reading
//! - [`query`]: the search language used by `list` and the TUI
//! - [`anki`]: a thin, typed AnkiConnect client
//! - [`sync`]: compare the kura and Anki, plan the changes, apply them
//! - [`commands`]: one module per CLI subcommand
//! - [`tui`]: the interactive browser

mod anki;
mod cli;
mod columns;
mod commands;
mod editor;
mod kdl_ext;
mod kura;
mod markup;
mod pitch;
mod query;
mod sync;
mod tui;

use std::process::ExitCode;

use clap::Parser;

fn main() -> ExitCode {
    let cli = cli::Cli::parse();
    commands::run(cli).unwrap_or_else(|err| {
        eprintln!("error: {err:#}");
        ExitCode::FAILURE
    })
}
