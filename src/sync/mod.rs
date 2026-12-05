//! Sync the kura into Anki in three steps:
//!
//! 1. **fetch** (`state.rs`): read what Anki currently has into plain values;
//! 2. **plan** (`schema.rs`, `notes.rs`, here): compare it with the
//!    kura and list the [`Change`]s needed. Pure functions, no I/O;
//! 3. **apply** (`apply.rs`): send the changes to Anki.
//!
//! A dry run is steps 1 and 2 only.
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

use anyhow::Result;

use crate::anki::AnkiConnect;
use crate::kura::{Kura, NoteType, depot};

pub use apply::apply;
pub use plan::{Change, Plan};
pub use render::render_field;
pub use render::{Rendered, render};

pub fn plan(kura: &Kura, anki: &AnkiConnect, prune: bool) -> Result<Plan> {
    let notes = kura.notes();
    let used: Vec<&NoteType> =
        kura.notetypes.values().filter(|nt| notes.iter().any(|n| n.notetype == nt.slug)).collect();
    let models: HashSet<String> = anki.model_names()?.into_iter().collect();

    let mut schema = Plan::default();
    let mut note_changes = Plan::default();
    // Cards of notes that --prune deletes.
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
fn media_plan(files: &[PathBuf], anki_names: impl FnOnce() -> Result<Vec<String>>) -> Result<Plan> {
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
