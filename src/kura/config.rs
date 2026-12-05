//! `kura.kdl`: marks a kura's root directory and holds its settings.
//!
//! ```kdl
//! name "animine"                     // kura name: its root deck in Anki
//! anki-url "http://127.0.0.1:8765"
//! default-file "core"
//! ```

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use super::depot;
use crate::kdl_ext;

pub const FILE_NAME: &str = "kura.kdl";

#[derive(Debug, Clone)]
pub struct Config {
    /// The kura's name: its root deck in Anki; every card goes in or below it.
    pub name: String,
    /// Address of the AnkiConnect add-on.
    pub anki_url: String,
    /// Deck file used by `kurodo add` when `--file` is not given.
    pub default_file: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self { name: String::new(), anki_url: "http://127.0.0.1:8765".into(), default_file: None }
    }
}

impl Config {
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(FILE_NAME);
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        let doc = kdl_ext::parse_document(&text, FILE_NAME)?;
        let config = doc.nodes().iter().try_fold(Config::default(), |config, node| {
            apply_setting(config, node)
                .with_context(|| kdl_ext::location(FILE_NAME, &text, node.span().offset()))
        })?;
        depot::validate_name(&config.name).with_context(|| format!("{FILE_NAME}: `name`"))?;
        Ok(config)
    }
}

fn apply_setting(config: Config, node: &kdl::KdlNode) -> Result<Config> {
    let value = kdl_ext::single_string(node)?.to_owned();
    Ok(match kdl_ext::name(node) {
        "name" => Config { name: value, ..config },
        "anki-url" => Config { anki_url: value, ..config },
        "default-file" => Config { default_file: Some(value), ..config },
        other => bail!("unknown setting `{other}` (known: name, anki-url, default-file)"),
    })
}

/// The nearest directory at or above `start` that contains `kura.kdl`.
pub fn find_upwards(start: &Path) -> Result<PathBuf> {
    start.ancestors().find(|dir| dir.join(FILE_NAME).is_file()).map(Path::to_path_buf).with_context(|| {
        format!(
            "not inside a kura: no {FILE_NAME} in {} or any parent directory \
             (cd into one, or pass --kura DIR / set KURODO_KURA)",
            start.display()
        )
    })
}

/// Checks that `dir` is a kura (contains `kura.kdl`).
pub fn ensure_kura(dir: &Path) -> Result<PathBuf> {
    match dir.join(FILE_NAME).is_file() {
        true => Ok(dir.to_path_buf()),
        false => bail!("{} is not a kura: it has no {FILE_NAME}", dir.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_kura_from_a_subdirectory() {
        let kura = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kura");
        assert_eq!(find_upwards(&kura.join("decks/nested")).unwrap(), kura);
        assert_eq!(find_upwards(&kura).unwrap(), kura);
        assert!(ensure_kura(&kura.join("decks")).is_err());
    }

    #[test]
    fn a_kura_needs_a_name() {
        let dir = std::env::temp_dir().join(format!("kurodo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE_NAME), "anki-url \"http://localhost:1\"\n").unwrap();
        let err = Config::load(&dir).unwrap_err();
        std::fs::write(dir.join(FILE_NAME), "name \"animine\"\n").unwrap();
        let config = Config::load(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(format!("{err:#}").contains("needs a name"), "{err:#}");
        assert_eq!(config.name, "animine");
    }
}
