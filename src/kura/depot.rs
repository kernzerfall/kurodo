//! The kura as a depot of decks. In Anki it is one deck tree whose root is
//! the kura's name (`name "animine"` in `kura.kdl`); decks written in deck
//! files are relative to that root:
//!
//! | in the deck file             | Anki deck                    |
//! |------------------------------|------------------------------|
//! | (no `deck`)                  | `animine`                    |
//! | `deck "Vokabeln"`            | `animine::Vokabeln`          |
//! | `deck "Anime::Frieren"`      | `animine::Anime::Frieren`    |
//!
//! Keeping each kura in its own deck tree means two kuras can share an Anki
//! profile (even a note type) without `sync --prune` touching each other's cards.

use anyhow::{Result, ensure};

const SEPARATOR: &str = "::";

/// The Anki deck for a note whose (relative) deck is `deck`.
pub fn anki_deck(depot: &str, deck: Option<&str>) -> String {
    match deck.map(str::trim).filter(|d| !d.is_empty()) {
        Some(deck) => format!("{depot}{SEPARATOR}{deck}"),
        None => depot.to_owned(),
    }
}

/// Whether an Anki deck is the kura's root deck or one below it.
pub fn contains(depot: &str, anki_deck: &str) -> bool {
    at_or_below(depot, anki_deck)
}

/// Whether two names are the same Anki deck: Anki ignores case.
pub fn same_deck(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Whether `deck` is `parent` or one of its subdecks, ignoring case.
pub fn at_or_below(parent: &str, deck: &str) -> bool {
    let (parent, deck) = (parent.to_lowercase(), deck.to_lowercase());
    deck == parent || deck.strip_prefix(&parent).is_some_and(|rest| rest.starts_with(SEPARATOR))
}

pub fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty(),
        "every kura needs a name (its root deck in Anki), e.g. name \"animine\""
    );
    ensure!(name.trim() == name, "must not start or end with spaces");
    ensure!(
        !name.starts_with(SEPARATOR) && !name.ends_with(SEPARATOR),
        "must not start or end with {SEPARATOR}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decks_are_placed_under_the_depot() {
        assert_eq!(anki_deck("animine", None), "animine");
        assert_eq!(anki_deck("animine", Some("")), "animine");
        assert_eq!(anki_deck("animine", Some("Anime::Frieren")), "animine::Anime::Frieren");
    }

    #[test]
    fn depot_membership_respects_deck_boundaries() {
        assert!(contains("animine", "animine"));
        assert!(contains("animine", "animine::Vokabeln"));
        assert!(!contains("animine", "animine2::Vokabeln"));
        assert!(!contains("animine", "Japanisch::Vokabeln"));
        assert!(contains("animine", "Animine::Vokabeln"));
    }

    #[test]
    fn deck_names_ignore_case() {
        assert!(same_deck("animine::Anime::Frieren", "animine::anime::frieren"));
        assert!(!same_deck("animine::Anime", "animine::Anime::Frieren"));
        assert!(at_or_below("animine::anime", "animine::Anime::Frieren"));
        assert!(!at_or_below("animine::Anime::Frieren", "animine::Anime"));
    }

    #[test]
    fn names_are_validated() {
        assert!(validate_name("animine").is_ok());
        assert!(validate_name("Japanese::animine").is_ok());
        assert!(validate_name("").is_err());
        assert!(validate_name("x::").is_err());
    }
}
