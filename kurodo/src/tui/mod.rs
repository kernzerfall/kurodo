//! Interactive browser: filter, inspect, edit, add, delete and move notes,
//! and run a sync, without leaving the terminal.
//!
//! - `app.rs`: state and key handling (no drawing)
//! - `view.rs`: drawing (no state changes)
//! - here: the event loop, and [`Job`]s that need the plain terminal
//!   (the editor, sync output)

mod app;
mod view;

use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyEventKind};

use crate::cli::SyncArgs;
use crate::commands::{add, edit, sync};
use kurodo_core::Kura;

use crate::editor;

pub use app::{App, Job, Outcome};

pub fn run(kura: Kura) -> Result<()> {
    let mut app = App::new(kura);
    let mut terminal = ratatui::init();
    let result = loop {
        if let Err(err) = terminal.draw(|frame| view::draw(frame, &mut app)) {
            break Err(err.into());
        }
        let key = match event::read() {
            Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => key,
            Ok(_) => continue,
            Err(err) => break Err(err.into()),
        };
        match app.handle_key(key) {
            Outcome::Continue => {}
            Outcome::Quit => break Ok(()),
            Outcome::Run(job) => {
                ratatui::restore();
                let status = run_job(&mut app, job);
                terminal = ratatui::init();
                app.after_job(status);
            }
        }
    };
    ratatui::restore();
    result
}

/// Runs a job in the normal terminal; returns a message for the status line.
fn run_job(app: &mut App, job: Job) -> String {
    let result = match job {
        Job::Edit(at) => edit::edit_at(&mut app.kura, at).map(|outcome| match outcome {
            edit::Outcome::Saved => "saved".to_owned(),
            edit::Outcome::Unchanged => "no changes".to_owned(),
            edit::Outcome::Cancelled => "edit cancelled".to_owned(),
        }),
        Job::Add(file) => add::interactive(&mut app.kura, file).map(|outcome| match outcome {
            add::Outcome::Added(id) => {
                app.select_id_later(id.clone());
                format!("added {id}")
            }
            add::Outcome::Covered(ids) => {
                // Keep the printed, unsaved note on screen until the user is done with it.
                let _ = editor::pause();
                app.select_id_later(ids[0].clone());
                format!("not added: already covered by {}", ids.join(" / "))
            }
            add::Outcome::Cancelled => "add cancelled".to_owned(),
        }),
        Job::Sync { dry_run } => {
            let result = sync::run(&mut app.kura, SyncArgs { dry_run, ..SyncArgs::default() });
            if let Err(err) = &result {
                eprintln!("error: {err:#}");
            }
            let _ = editor::pause();
            result.map(|()| if dry_run { "dry run done" } else { "synced" }.to_owned())
        }
    };
    result.unwrap_or_else(|err| {
        eprintln!("error: {err:#}");
        let _ = editor::pause();
        format!("error: {err}")
    })
}
