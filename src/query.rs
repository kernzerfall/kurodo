//! Search queries for `kurodo list` and the TUI filter.

use crate::kura::Note;
use crate::markup;

pub const HELP: &str = "\
Query syntax: whitespace-separated terms; a note matches when all terms do.
Matching ignores case and markup ([base|ruby] matches both base and ruby).

  cat             any field contains \"cat\"
  Word:ca         the Word field contains \"ca\" (field names ignore case)
  deck:anime      the note's Anki deck (kura name included) contains \"anime\"
  tag:n5          some tag contains \"n5\"
  type:vocab      note type
  file:core       deck file path contains \"core\"
  id:3fa          id starts with 3fa
  -term           any of the above, negated";

#[derive(Debug, Clone, Default)]
pub struct Query {
    terms: Vec<Term>,
}

#[derive(Debug, Clone)]
struct Term {
    negated: bool,
    scope: Scope,
    /// Lower-cased.
    needle: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Scope {
    AnyField,
    Field(String),
    Deck,
    Tag,
    Type,
    File,
    Id,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        Self { terms: text.split_whitespace().filter_map(Term::parse).collect() }
    }

    pub fn matches(&self, note: &Note) -> bool {
        self.terms.iter().all(|term| term.matches(note) != term.negated)
    }
}

impl Term {
    fn parse(word: &str) -> Option<Self> {
        let (negated, word) = match word.strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (true, rest),
            _ => (false, word),
        };
        let (scope, needle) = match word.split_once(':') {
            Some((key, value)) if !key.is_empty() && !value.is_empty() => (Scope::from_key(key), value),
            _ => (Scope::AnyField, word),
        };
        Some(Self { negated, scope, needle: needle.to_lowercase() })
    }

    fn matches(&self, note: &Note) -> bool {
        let needle = self.needle.as_str();
        match &self.scope {
            Scope::AnyField => note.fields.iter().any(|(_, value)| text_contains(value, needle)),
            Scope::Field(name) => note
                .fields
                .iter()
                .any(|(field, value)| field.eq_ignore_ascii_case(name) && text_contains(value, needle)),
            Scope::Deck => contains(&note.anki_deck, needle),
            Scope::Tag => note.tags.iter().any(|tag| contains(tag, needle)),
            Scope::Type => contains(&note.notetype, needle),
            Scope::File => contains(&note.file.to_string_lossy(), needle),
            Scope::Id => note.id.as_deref().is_some_and(|id| id.to_lowercase().starts_with(needle)),
        }
    }
}

impl Scope {
    fn from_key(key: &str) -> Self {
        match key.to_lowercase().as_str() {
            "deck" => Self::Deck,
            "tag" | "tags" => Self::Tag,
            "type" | "notetype" => Self::Type,
            "file" => Self::File,
            "id" => Self::Id,
            _ => Self::Field(key.to_owned()),
        }
    }
}

fn contains(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(needle)
}

/// Matches the source text (finds ruby text in `[base|ruby]`) or its plain
/// form (finds words split up by markup).
fn text_contains(source: &str, needle: &str) -> bool {
    contains(source, needle) || contains(&markup::to_plain(source), needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kura::NoteRef;

    fn note() -> Note {
        Note {
            at: NoteRef { file: 0, index: 0 },
            file: "decks/core.kdl".into(),
            notetype: "vocab".into(),
            id: Some("abc123".into()),
            deck: Some("Vocab".into()),
            anki_deck: "japanese::Vocab".into(),
            tags: vec!["japanese".into()],
            fields: vec![
                ("Word".into(), "付き合う".into()),
                ("Example".into(), "<<付き合って>>[下|くだ]さい".into()),
            ],
        }
    }

    #[test]
    fn terms_combine_with_and() {
        assert!(Query::parse("付き合 deck:japanese").matches(&note()));
        assert!(!Query::parse("付き合 deck:anime").matches(&note()));
    }

    #[test]
    fn field_scope_negation_and_markup() {
        assert!(Query::parse("word:付き").matches(&note()));
        assert!(!Query::parse("Word:くだ").matches(&note()));
        assert!(Query::parse("Example:くだ").matches(&note()));
        assert!(Query::parse("example:って下").matches(&note()));
        assert!(Query::parse("-tag:anime id:ABC").matches(&note()));
    }
}
