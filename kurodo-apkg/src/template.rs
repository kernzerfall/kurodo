//! Which cards a note gets. Anki makes a card for a template when its front
//! shows at least one non-empty field; `{{#F}}…{{/F}}` shows its inside only
//! when `F` is non-empty, `{{^F}}…{{/F}}` only when it is empty.

use std::sync::LazyLock;

use regex::Regex;

/// Anki's "empty field": only whitespace, `&nbsp;`, `<br>` and `<div>` tags.
static EMPTY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:\s|&nbsp;|\u{a0}|</?(?:br|div)\s*/?>)*$").expect("empty field regex")
});

pub fn is_empty(html: &str) -> bool {
    EMPTY.is_match(html)
}

/// A `{{…}}` tag of a template.
#[derive(Debug, PartialEq, Eq)]
enum Tag<'a> {
    /// `{{F}}`, `{{text:F}}`, … (filters dropped)
    Field(&'a str),
    /// `{{#F}}`
    If(&'a str),
    /// `{{^F}}`
    Unless(&'a str),
    /// `{{/F}}`
    End,
}

fn tags(template: &str) -> impl Iterator<Item = Tag<'_>> {
    template.split("{{").skip(1).filter_map(|rest| {
        let inner = rest.split_once("}}")?.0.trim();
        Some(match inner.chars().next()? {
            '#' => Tag::If(inner[1..].trim()),
            '^' => Tag::Unless(inner[1..].trim()),
            '/' => Tag::End,
            _ => Tag::Field(inner.rsplit(':').next().unwrap_or(inner).trim()),
        })
    })
}

/// Whether the template, filled with the note's fields, shows any of them.
/// `value(name)` is `None` for names that aren't fields (`Tags`, `FrontSide`,
/// …), which count as empty.
pub fn shows_a_field<'v>(template: &str, value: impl Fn(&str) -> Option<&'v str>) -> bool {
    let filled = |name: &str| value(name).is_some_and(|v| !is_empty(v));
    let mut open: Vec<bool> = Vec::new();
    for tag in tags(template) {
        let visible = open.iter().all(|shown| *shown);
        match tag {
            Tag::If(name) => open.push(visible && filled(name)),
            Tag::Unless(name) => open.push(visible && !filled(name)),
            Tag::End => {
                open.pop();
            }
            Tag::Field(name) if visible && filled(name) => return true,
            Tag::Field(_) => {}
        }
    }
    false
}

/// Fields a template names outside `{{^…}}` sections, in order of first
/// use: the old-style `req` list older Anki versions read.
pub fn referenced_fields(template: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut negated = 0usize;
    let mut open: Vec<bool> = Vec::new();
    for tag in tags(template) {
        match tag {
            Tag::If(name) => {
                open.push(false);
                if negated == 0 && !found.contains(&name) {
                    found.push(name);
                }
            }
            Tag::Unless(_) => {
                open.push(true);
                negated += 1;
            }
            Tag::End => {
                if open.pop() == Some(true) {
                    negated -= 1;
                }
            }
            Tag::Field(name) if negated == 0 && !found.contains(&name) => found.push(name),
            Tag::Field(_) => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shows(template: &str, fields: &[(&'static str, &'static str)]) -> bool {
        shows_a_field(template, |name| fields.iter().find(|(n, _)| *n == name).map(|(_, v)| *v))
    }

    #[test]
    fn plain_fields_and_filters() {
        assert!(shows("<b>{{Word}}</b>", &[("Word", "x")]));
        assert!(shows("{{furigana:Word}}", &[("Word", "x")]));
        assert!(!shows("{{Word}}", &[("Word", " <br> &nbsp;")]));
        assert!(!shows("{{Tags}} {{FrontSide}}", &[("Word", "x")]));
    }

    #[test]
    fn conditionals_hide_their_inside() {
        let t = "{{#Audio}}{{Word}}{{/Audio}}";
        assert!(!shows(t, &[("Word", "x"), ("Audio", "")]));
        assert!(shows(t, &[("Word", "x"), ("Audio", "a")]));
        assert!(shows("{{^Audio}}{{Word}}{{/Audio}}", &[("Word", "x"), ("Audio", "")]));
        assert!(!shows("{{^Word}}{{Word}}{{/Word}}", &[("Word", "x")]));
    }

    #[test]
    fn referenced_fields_skip_negated_sections() {
        let t = "{{Word}} {{#Pitch}}{{Pitch}}{{/Pitch}} {{^Reading}}{{Meaning}}{{/Reading}} {{text:Word}}";
        assert_eq!(referenced_fields(t), ["Word", "Pitch"]);
    }
}
