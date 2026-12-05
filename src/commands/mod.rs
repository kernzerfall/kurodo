//! One module per subcommand. Each takes the opened kura and its
//! arguments, does its work through [`crate::kura`], and prints the
//! result. The TUI reuses the interactive ones (`add`, `edit`, `sync`).

pub mod add;
mod check;
mod decks;
pub mod edit;
mod export;
mod list;
mod move_notes;
mod new_deck;
mod remove;
mod show;
pub mod sync;

use std::process::ExitCode;

use anyhow::Result;

use crate::cli::{Cli, Command};
use crate::kura::Kura;
use crate::tui;

pub fn run(cli: Cli) -> Result<ExitCode> {
    let mut kura = Kura::locate_and_open(cli.kura.as_deref())?;
    let done = |result: Result<()>| result.map(|()| ExitCode::SUCCESS);
    match cli.command.unwrap_or(Command::Tui) {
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
        Command::Tui => done(tui::run(kura)),
    }
}
