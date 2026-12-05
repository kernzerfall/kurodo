//! Running the user's editor on a note and reading it back.

use std::io::{BufRead, Write};
use std::process::Command;

use anyhow::{Context, Result, bail};
use kurodo_core::NoteType;
use kurodo_core::kdl::KdlNode;
use kurodo_core::kura::snippet;

/// Opens `initial` in `$VISUAL`/`$EDITOR` until it parses as a note of type
/// `nt` or the user gives up. `Ok(None)` means cancelled.
pub fn edit_note(nt: &NoteType, initial: &str, expected_id: Option<&str>) -> Result<Option<KdlNode>> {
    let path = std::env::temp_dir().join(format!("kurodo-{}.kdl", std::process::id()));
    std::fs::write(&path, initial)?;
    let result = loop {
        if let Err(err) = run_editor(&path) {
            break Err(err);
        }
        let text = std::fs::read_to_string(&path)?;
        match snippet::parse(nt, &text, expected_id) {
            Ok(note) => break Ok(note),
            Err(err) => {
                eprintln!("{:#}", anyhow::Error::from(err));
                if !confirm("Edit again?")? {
                    break Ok(None);
                }
            }
        }
    };
    let _ = std::fs::remove_file(&path);
    result
}

fn run_editor(path: &std::path::Path) -> Result<()> {
    let editor =
        std::env::var("VISUAL").or_else(|_| std::env::var("EDITOR")).unwrap_or_else(|_| "vi".to_owned());
    // Allows editors with arguments, e.g. EDITOR="code --wait".
    let mut words = editor.split_whitespace();
    let program = words.next().context("$EDITOR is empty")?;
    let status = Command::new(program)
        .args(words)
        .arg(path)
        .status()
        .with_context(|| format!("starting editor {editor:?}"))?;
    if !status.success() {
        bail!("editor {editor:?} exited with {status}");
    }
    Ok(())
}

/// Asks a yes/no question on the terminal; Enter means yes.
pub fn confirm(question: &str) -> Result<bool> {
    print!("{question} [Y/n] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    Ok(!answer.trim().to_lowercase().starts_with('n'))
}

/// Asks a yes/no question with no default; repeats until answered.
pub fn ask_yes_no(question: &str) -> Result<bool> {
    loop {
        print!("{question} [y/n] ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        if std::io::stdin().lock().read_line(&mut answer)? == 0 {
            bail!("no answer (end of input)");
        }
        match answer.trim().to_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => println!("Please answer y or n."),
        }
    }
}

/// Waits for Enter (used after output the TUI would otherwise hide).
pub fn pause() -> Result<()> {
    print!("\nPress Enter to return… ");
    std::io::stdout().flush()?;
    std::io::stdin().lock().read_line(&mut String::new())?;
    Ok(())
}
