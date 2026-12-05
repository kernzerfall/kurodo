//! `kurodo add`, and adding from the TUI.
//!
//! Before a note is saved, its main field (e.g. Word) is looked up in the
//! whole kura. If notes with that value exist, they are shown and the user
//! decides whether one of them already covers the new note.

use std::io::IsTerminal;

use anyhow::{Context, Result, bail};
use kurodo_core::kdl::KdlNode;
use kurodo_core::kura::snippet;
use kurodo_core::{Kura, Note, NoteType};

use crate::cli::AddArgs;
use crate::editor;

pub enum Outcome {
    Added(String),
    /// The user said one of these existing notes (ids) already covers it.
    Covered(Vec<String>),
    Cancelled,
}

pub fn run(kura: &mut Kura, args: &AddArgs) -> Result<()> {
    let file = match &args.file {
        Some(spec) => super::resolve_file(kura, spec)?,
        None => super::default_file(kura)?,
    };
    let nt = notetype(kura, file)?;
    let file_deck = kura.files[file].deck();
    let deck = args.deck.as_deref().filter(|deck| Some(*deck) != file_deck);

    let (note, from_editor) = match args.fields.is_empty() {
        true => (ask_in_editor(kura, file, &nt, deck, &args.tags)?, true),
        false => (Some(snippet::generate(&nt, &assignments(&nt, &args.fields)?, deck, &args.tags)?), false),
    };
    let outcome = match note {
        None => Outcome::Cancelled,
        Some(note) => add_unless_covered(kura, file, &nt, note, args.force, from_editor)?,
    };
    match outcome {
        Outcome::Added(id) => println!("added {id} to {}", kura.files[file].rel.display()),
        Outcome::Covered(ids) => println!("not added: already covered by {}", ids.join(" / ")),
        Outcome::Cancelled => println!("cancelled, nothing added"),
    }
    Ok(())
}

/// Opens a blank note for `file` in the editor and adds it. Used by the TUI.
pub fn interactive(kura: &mut Kura, file: usize) -> Result<Outcome> {
    let nt = notetype(kura, file)?;
    match ask_in_editor(kura, file, &nt, None, &[])? {
        None => Ok(Outcome::Cancelled),
        Some(note) => add_unless_covered(kura, file, &nt, note, false, true),
    }
}

fn notetype(kura: &Kura, file: usize) -> Result<NoteType> {
    kura.notetype_of_file(file).cloned().with_context(|| {
        format!("{} has no known notetype (see `kurodo check`)", kura.files[file].rel.display())
    })
}

fn ask_in_editor(
    kura: &Kura,
    file: usize,
    nt: &NoteType,
    deck: Option<&str>,
    tags: &[String],
) -> Result<Option<KdlNode>> {
    let context = format!("New note in {}", kura.files[file].rel.display());
    let text = snippet::blank(nt, deck, tags) + &snippet::help(nt, &context);
    editor::edit_note(nt, &text, None)
}

/// Saves the note, unless notes with the same main field exist and the user
/// says one of them already covers it.
fn add_unless_covered(
    kura: &mut Kura,
    file: usize,
    nt: &NoteType,
    note: KdlNode,
    force: bool,
    from_editor: bool,
) -> Result<Outcome> {
    let field = nt.main_field();
    let value = snippet::field_value(&note, field).unwrap_or_default().to_owned();
    let existing = kura.notes_with_main_value(&value);

    if !existing.is_empty() && !force {
        if !std::io::stdin().is_terminal() {
            bail!(
                "{field} {value:?} already exists ({}); look at it with `kurodo show`, \
                 then use --force if the new note is really different",
                existing.iter().map(Note::location).collect::<Vec<_>>().join(", ")
            );
        }
        show_existing(kura, field, &value, &existing);
        let question = match existing.len() {
            1 => "Does this note already cover the new one? (y: don't add, n: add anyway)",
            _ => "Does one of these notes already cover the new one? (y: don't add, n: add anyway)",
        };
        if editor::ask_yes_no(question)? {
            if from_editor {
                println!("\nYour new note was not saved; here it is in case you want to merge it:\n");
                print!("{}", snippet::note_text(&note));
            }
            let ids = existing.iter().map(|n| n.id.clone().unwrap_or_else(|| n.location())).collect();
            return Ok(Outcome::Covered(ids));
        }
    }

    let id = kura.add_note(file, note);
    kura.save()?;
    Ok(Outcome::Added(id))
}

fn show_existing(kura: &Kura, field: &str, value: &str, existing: &[Note]) {
    println!("\n{field} {value:?} is already in the kura:");
    for note in existing {
        println!("\n// {}", super::show::describe(note));
        print!("{}", snippet::note_text(kura.note_node(note.at)));
    }
    println!();
}

/// `Word=魔法` → (`Word`, `魔法`), with the field name matched to the note type.
fn assignments(nt: &NoteType, args: &[String]) -> Result<Vec<(String, String)>> {
    args.iter()
        .map(|arg| {
            let Some((key, value)) = arg.split_once('=') else {
                bail!("expected FIELD=VALUE, got {arg:?}");
            };
            let field = nt.field_names().find(|f| f.eq_ignore_ascii_case(key.trim())).with_context(|| {
                format!("unknown field {key:?} (fields: {})", nt.field_names().collect::<Vec<_>>().join(", "))
            })?;
            Ok((field.to_owned(), value.to_owned()))
        })
        .collect()
}
