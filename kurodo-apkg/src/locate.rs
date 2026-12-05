//! Finding the kura to work on: `--kura DIR` / `KURODO_KURA`, else the
//! nearest directory at or above the current one that holds `kura.kdl`.
//! The library only ever opens a directory it is given.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use kurodo_core::kura::CONFIG_FILE;

/// The kura directory: `dir` if given (it must be a kura), else the
/// nearest one at or above the current directory.
pub fn kura_root(dir: Option<&Path>) -> Result<PathBuf> {
    match dir {
        Some(dir) => ensure_kura(dir),
        None => find_upwards(&std::env::current_dir()?),
    }
}

/// The nearest directory at or above `start` that contains `kura.kdl`.
fn find_upwards(start: &Path) -> Result<PathBuf> {
    start.ancestors().find(|dir| dir.join(CONFIG_FILE).is_file()).map(Path::to_path_buf).with_context(|| {
        format!(
            "not inside a kura: no {CONFIG_FILE} in {} or any parent directory \
             (cd into one, or pass --kura DIR / set KURODO_KURA)",
            start.display()
        )
    })
}

/// Checks that `dir` is a kura (contains `kura.kdl`).
fn ensure_kura(dir: &Path) -> Result<PathBuf> {
    match dir.join(CONFIG_FILE).is_file() {
        true => Ok(dir.to_path_buf()),
        false => bail!("{} is not a kura: it has no {CONFIG_FILE}", dir.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_kura_from_a_subdirectory() {
        let kura = crate::fixture_root().canonicalize().unwrap();
        assert_eq!(find_upwards(&kura.join("decks/nested")).unwrap(), kura);
        assert_eq!(find_upwards(&kura).unwrap(), kura);
        assert!(ensure_kura(&kura.join("decks")).is_err());
    }
}
