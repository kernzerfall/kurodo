//! kurodo-apkg: Anki packages for a kura. `init` starts a new kura from a
//! package; `export` writes a kura as one, e.g. to publish it from CI.
//! Everything else, syncing your own Anki included, is `kurodo`.

mod cli;
mod export;
mod init;
mod locate;

use std::process::ExitCode;

use clap::Parser;

use cli::{Cli, Command};

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Init(args) => init::run(&args),
        Command::Export(args) => export::run(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

/// The test kura in `kurodo-core`'s fixtures.
#[cfg(test)]
fn fixture_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kurodo-core/tests/fixtures/kura")
}
