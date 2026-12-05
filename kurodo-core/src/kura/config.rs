//! `kura.kdl`: marks a kura's root directory and holds its settings.
//!
//! ```kdl
//! name "animine"                     // kura name: its root deck in Anki
//! anki-url "http://127.0.0.1:8765"
//! default-file "core"
//! ```
//!
//! Finding the kura (e.g. walking up from the current directory) is up to
//! the caller; this module only reads the file in a known directory.

use std::path::Path;

use super::depot;
use crate::error::{Error, IoAction, Result, SettingError};
use crate::kdl_ext;

pub const FILE_NAME: &str = "kura.kdl";

#[derive(Debug, Clone)]
pub struct Config {
    /// The kura's name: its root deck in Anki; every card goes in or below it.
    pub name: String,
    /// Address of the AnkiConnect add-on.
    pub anki_url: String,
    /// Deck file used when adding a note without naming one.
    pub default_file: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self { name: String::new(), anki_url: "http://127.0.0.1:8765".into(), default_file: None }
    }
}

impl Config {
    /// Reads `kura.kdl` in the kura directory `root`.
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(FILE_NAME);
        let text = std::fs::read_to_string(&path).map_err(Error::io(IoAction::Reading, &path))?;
        let doc = kdl_ext::parse_document(&text, FILE_NAME)?;
        let config = doc.nodes().iter().try_fold(Config::default(), |config, node| {
            apply_setting(config, node).map_err(|source| Error::Setting {
                at: kdl_ext::location(FILE_NAME, &text, node.span().offset()),
                source,
            })
        })?;
        depot::validate_name(&config.name).map_err(Error::KuraName)?;
        Ok(config)
    }
}

fn apply_setting(config: Config, node: &kdl::KdlNode) -> Result<Config, SettingError> {
    let value = kdl_ext::single_string(node)?.to_owned();
    Ok(match kdl_ext::name(node) {
        "name" => Config { name: value, ..config },
        "anki-url" => Config { anki_url: value, ..config },
        "default-file" => Config { default_file: Some(value), ..config },
        other => {
            return Err(SettingError::Unknown {
                name: other.to_owned(),
                known: "name, anki-url, default-file",
            });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kura_needs_a_name() {
        let dir = std::env::temp_dir().join(format!("kurodo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE_NAME), "anki-url \"http://localhost:1\"\n").unwrap();
        let err = Config::load(&dir).unwrap_err();
        std::fs::write(dir.join(FILE_NAME), "name \"animine\"\n").unwrap();
        let config = Config::load(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(matches!(err, Error::KuraName(crate::error::NameError::Empty)), "{err:?}");
        assert_eq!(config.name, "animine");
    }
}
