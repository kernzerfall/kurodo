//! Sync the kura into Anki in three steps:
//!
//! 1. **fetch** (`state.rs`): read what Anki currently has into plain values;
//! 2. **plan** (`schema.rs`, `notes.rs`, here): compare it with the
//!    kura and list the [`Change`]s needed. Pure functions, no I/O;
//! 3. **apply** (`apply.rs`): send the changes to Anki.
//!
//! A dry run is steps 1 and 2 only.
//!
//! [`run`] does a whole sync. A frontend that reports progress as it goes
//! calls the steps itself, in this order: [`preflight`], [`connect`],
//! [`assign_ids`], [`plan`], [`apply`] (and optionally
//! [`AnkiConnect::sync_ankiweb`]).
//!
//! Deliberately conservative: tags are only added, never removed (Anki's own
//! tags like `leech` survive); fields, templates and notes that exist only in
//! Anki are reported, not deleted (notes are deleted with `--prune`). Decks
//! of the kura that end up empty and that the kura no longer names are
//! deleted.

mod apply;
mod decks;
mod notes;
mod plan;
mod render;
mod schema;
mod state;

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

use crate::anki::AnkiConnect;
use crate::error::{Error, Result};
use crate::kura::{Issue, Kura, NoteType, depot};

pub use apply::{Failure, apply};
pub use plan::{Change, NoteUpdate, Plan, Warning};
pub use render::render_field;
pub use render::{Rendered, render};
pub use state::{AnkiNote, ModelState};

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Plan only: change nothing in Anki, and keep new ids in memory.
    pub dry_run: bool,
    /// Delete Anki notes whose id is gone from the kura.
    pub prune: bool,
    /// Afterwards sync Anki with AnkiWeb (not in a dry run).
    pub ankiweb: bool,
}

/// What [`run`] did.
#[derive(Debug, Clone, Default)]
pub struct Report {
    /// Warnings from the kura check (errors stop the sync).
    pub issues: Vec<Issue>,
    /// Deck files written because notes got new ids.
    pub saved: Vec<PathBuf>,
    pub plan: Plan,
    /// What Anki refused while applying the plan.
    pub failures: Vec<Failure>,
    /// Whether the plan was applied (not a dry run).
    pub applied: bool,
    /// Whether Anki then synced with AnkiWeb.
    pub ankiweb: bool,
}

/// Syncs the kura into Anki: every step, start to finish.
pub fn run(kura: &mut Kura, options: Options) -> Result<Report> {
    let issues = preflight(kura)?;
    let anki = connect(kura)?;
    let saved = assign_ids(kura, !options.dry_run)?;
    let plan = plan(kura, &anki, options.prune)?;
    if options.dry_run {
        return Ok(Report { issues, saved, plan, ..Report::default() });
    }
    let failures = apply(&anki, &plan)?;
    if options.ankiweb {
        anki.sync_ankiweb()?;
    }
    Ok(Report { issues, saved, plan, failures, applied: true, ankiweb: options.ankiweb })
}

/// Checks the kura. With errors, fails with [`Error::InvalidKura`];
/// otherwise returns the warnings.
pub fn preflight(kura: &Kura) -> Result<Vec<Issue>> {
    let (errors, warnings): (Vec<_>, Vec<_>) = kura.issues().into_iter().partition(Issue::is_error);
    match errors.is_empty() {
        true => Ok(warnings),
        false => Err(Error::InvalidKura { errors }),
    }
}

/// Connects to AnkiConnect at the kura's `anki-url` and checks it answers.
pub fn connect(kura: &Kura) -> Result<AnkiConnect> {
    let anki = AnkiConnect::new(&kura.config.anki_url);
    let version = anki.version()?;
    log::debug!("AnkiConnect at {} answers, API version {version}", kura.config.anki_url);
    Ok(anki)
}

/// Gives new notes their ids before anything reaches Anki, so a failed sync
/// can't leave notes in Anki that the kura doesn't know. With `save`, writes
/// the changed deck files and returns their paths; otherwise the ids stay
/// in memory (enough to plan).
pub fn assign_ids(kura: &mut Kura, save: bool) -> Result<Vec<PathBuf>> {
    match kura.assign_missing_ids() > 0 && save {
        true => kura.save(),
        false => Ok(Vec::new()),
    }
}

/// Compares the kura with Anki and lists the changes a sync makes. Notes
/// need ids (see [`assign_ids`]).
pub fn plan(kura: &Kura, anki: &AnkiConnect, prune: bool) -> Result<Plan> {
    let notes = kura.notes();
    let used: Vec<&NoteType> =
        kura.notetypes.values().filter(|nt| notes.iter().any(|n| n.notetype == nt.slug)).collect();
    let models: HashSet<String> = anki.model_names()?.into_iter().collect();

    let mut schema = Plan::default();
    let mut note_changes = Plan::default();
    // Cards of notes that pruning deletes.
    let mut gone_cards = HashSet::new();
    for nt in used {
        let exists = models.contains(&nt.name);
        let model = exists.then(|| state::fetch_model(anki, &nt.name)).transpose()?;
        schema.extend(schema::plan(nt, model.as_ref()));

        let rendered = notes.iter().filter(|n| n.notetype == nt.slug).map(|n| render(nt, n));
        let rendered = rendered.collect::<Result<Vec<_>>>()?;
        let in_anki = match exists {
            true => state::fetch_notes(anki, &nt.name)?,
            false => Vec::new(),
        };
        let part = notes::plan(nt, &kura.config.name, &rendered, &in_anki, prune);
        let deleted: HashSet<u64> = part
            .changes
            .iter()
            .filter_map(|change| match change {
                Change::DeleteNotes { notes, .. } => Some(notes.iter().map(|(nid, _)| *nid)),
                _ => None,
            })
            .flatten()
            .collect();
        gone_cards.extend(
            in_anki.iter().filter(|a| deleted.contains(&a.nid)).flat_map(|a| a.cards.iter().copied()),
        );
        note_changes.extend(part);
    }

    let media = media_plan(&kura.media_files()?, || anki.media_names())?;
    let deck_names = anki.deck_names()?;
    let created = decks::create_plan(&note_changes.changes, &deck_names);
    let deck_cards = state::fetch_depot_decks(anki, &kura.config.name, &deck_names)?;
    let deleted = decks::delete_plan(&deck_cards, &kura_decks(kura), &note_changes.changes, &gone_cards);
    Ok([schema, media, created, note_changes, deleted].into_iter().fold(Plan::default(), |mut all, part| {
        all.extend(part);
        all
    }))
}

/// Upload media files Anki doesn't have (matched by file name only).
fn media_plan(
    files: &[PathBuf],
    anki_names: impl FnOnce() -> crate::anki::Result<Vec<String>>,
) -> Result<Plan> {
    if files.is_empty() {
        return Ok(Plan::default());
    }
    let have: HashSet<String> = anki_names()?.into_iter().collect();
    let changes = files
        .iter()
        .filter_map(|path| Some((path.file_name()?.to_string_lossy().into_owned(), path)))
        .filter(|(name, _)| !have.contains(name))
        .map(|(name, path)| Change::StoreMedia { name, path: path.clone() })
        .collect();
    Ok(Plan { changes, ..Plan::default() })
}

/// The Anki decks the kura names: every note's deck and every file's.
fn kura_decks(kura: &Kura) -> BTreeSet<String> {
    let files = kura.files.iter().map(|file| depot::anki_deck(&kura.config.name, file.deck()));
    kura.notes().into_iter().map(|note| note.anki_deck).chain(files).collect()
}
