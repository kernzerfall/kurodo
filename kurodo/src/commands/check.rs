use std::process::ExitCode;

use anyhow::Result;

use kurodo_core::Kura;

pub fn run(kura: &Kura) -> Result<ExitCode> {
    let mut issues = kura.issues();
    issues.sort_by_key(|issue| issue.severity);
    issues.iter().for_each(|issue| println!("{issue}"));

    let errors = issues.iter().filter(|issue| issue.is_error()).count();
    let without_id = kura.notes().iter().filter(|note| note.id.is_none()).count();
    println!(
        "{} notes in {} deck files, {} note types: {errors} error(s), {} warning(s){}",
        kura.notes().len(),
        kura.files.len(),
        kura.notetypes.len(),
        issues.len() - errors,
        match without_id {
            0 => String::new(),
            n => format!(", {n} new note(s) get an id on the next sync"),
        }
    );
    Ok(if errors == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
