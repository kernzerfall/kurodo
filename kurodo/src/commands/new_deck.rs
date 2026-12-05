use anyhow::{Result, bail};

use kurodo_core::Kura;

use crate::cli::NewDeckArgs;

pub fn run(kura: &mut Kura, args: &NewDeckArgs) -> Result<()> {
    let notetype = match (&args.notetype, kura.notetypes.len()) {
        (Some(slug), _) => slug.clone(),
        (None, 1) => kura.notetypes.keys().next().cloned().unwrap_or_default(),
        (None, _) => {
            let known: Vec<&str> = kura.notetypes.keys().map(String::as_str).collect();
            bail!("pick a note type with --notetype ({})", known.join(", "));
        }
    };
    let file = kura.create_deck_file(&args.path, &notetype, args.deck.as_deref(), &args.tags)?;
    kura.save()?;
    println!("created {}", kura.files[file].rel.display());
    Ok(())
}
