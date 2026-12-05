//! kurodo: an Anki depot manager. Notes, note types and styling live as plain
//! KDL files in a *kura*; kurodo manages them and syncs them to Anki.
//!
//! The kura on disk (deck files, note types, media) is the source of
//! truth for note content and card styling. `kurodo sync` pushes it into a
//! running Anki through the AnkiConnect add-on; scheduling and review history
//! stay in Anki and are never touched.
//!
//! This crate is the user interface; the kura itself, rendering and sync
//! live in the `kurodo-core` library. Module map:
//!
//! - [`locate`]: finding the kura (walking up from `$PWD`)
//! - [`commands`]: one module per CLI subcommand
//! - [`tui`]: the interactive browser
//! - [`editor`]: `$EDITOR` and terminal prompts
//! - [`columns`]: aligned terminal output

mod cli;
mod columns;
mod commands;
mod editor;
mod locate;
mod tui;

use std::process::ExitCode;

use clap::Parser;

/// The test kura in the library's fixtures.
#[cfg(test)]
fn fixture_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kurodo-core/tests/fixtures/kura")
}

fn main() -> ExitCode {
    let cli = cli::Cli::parse();
    commands::run(cli).unwrap_or_else(|err| {
        eprintln!("error: {err:#}");
        ExitCode::FAILURE
    })
}
