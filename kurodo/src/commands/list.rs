use std::io::IsTerminal;

use anyhow::Result;

use kurodo_core::query::Query;
use kurodo_core::{Kura, Note};

use crate::cli::ListArgs;
use crate::columns;

pub fn run(kura: &Kura, args: &ListArgs) -> Result<()> {
    let query = Query::parse(&args.query.join(" "));
    let all = kura.notes();
    let hits: Vec<&Note> = all.iter().filter(|note| query.matches(note)).collect();

    if args.ids {
        hits.iter().filter_map(|note| note.id.as_deref()).for_each(|id| println!("{id}"));
        return Ok(());
    }
    let rows: Vec<Vec<String>> = hits.iter().map(|note| row(kura, note, args.long)).collect();
    columns::print(&rows);
    if std::io::stdout().is_terminal() {
        eprintln!("{} of {} notes", hits.len(), all.len());
    }
    Ok(())
}

/// One line of `list`: id, (deck and location,) then the summary fields.
pub fn row(kura: &Kura, note: &Note, long: bool) -> Vec<String> {
    let id = note.id.clone().unwrap_or_else(|| "(new)".to_owned());
    let details = long.then(|| [note.location(), note.notetype.clone(), note.anki_deck.clone()]);
    let summary = note.summary(kura.notetype(note)).into_iter().map(|s| columns::one_line(&s));
    [id].into_iter().chain(details.into_iter().flatten()).chain(summary).collect()
}
