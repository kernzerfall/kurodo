//! A single note as text: what a frontend shows, or lets the user edit to
//! add or change a note. The text is exactly the note's KDL from its deck
//! file, with a help comment below it.

use kdl::KdlNode;

use super::deck_file::{NOTE, first_string};
use super::issues::note_problems;
use super::notetype::NoteType;
use crate::error::{Result, SnippetError};
use crate::kdl_ext::{self, INDENT};

/// The note's KDL without the comments and blank lines before it.
pub fn note_text(node: &KdlNode) -> String {
    let mut node = node.clone();
    if let Some(format) = node.format_mut() {
        format.leading.clear();
        format.trailing.clear();
        format.terminator = "\n".to_owned();
    }
    node.to_string()
}

/// The value of `field` in a note node, if set.
pub fn field_value<'a>(node: &'a KdlNode, field: &str) -> Option<&'a str> {
    kdl_ext::children(node).iter().find(|child| kdl_ext::name(child) == field).and_then(first_string)
}

/// A note in the canonical layout, from plain values. Fields with empty
/// values are left out.
pub fn generate(
    nt: &NoteType,
    fields: &[(String, String)],
    deck: Option<&str>,
    tags: &[String],
) -> Result<KdlNode> {
    let field_lines = nt.field_names().filter_map(|name| {
        let value = fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())?;
        (!value.trim().is_empty())
            .then(|| format!("{INDENT}{} {}\n", kdl_ext::identifier(name), kdl_ext::literal(value, 1)))
    });
    let deck_line = deck.map(|d| format!("{INDENT}deck {}\n", kdl_ext::quoted(d)));
    let tags_line = (!tags.is_empty()).then(|| {
        let quoted: Vec<String> = tags.iter().map(|t| kdl_ext::quoted(t)).collect();
        format!("{INDENT}tags {}\n", quoted.join(" "))
    });
    let body: String = field_lines.chain(deck_line).chain(tags_line).collect();
    kdl_ext::parse_node(&format!("{NOTE} {{\n{body}}}"))
}

/// Starting text for a new note: every field empty, plus the given deck
/// override and tags.
pub fn blank(nt: &NoteType, deck: Option<&str>, tags: &[String]) -> String {
    let fields = nt.field_names().map(|name| format!("{INDENT}{} \"\"\n", kdl_ext::identifier(name)));
    let deck = deck.map(|d| format!("{INDENT}deck {}\n", kdl_ext::quoted(d)));
    let tags = (!tags.is_empty()).then(|| {
        let quoted: Vec<String> = tags.iter().map(|t| kdl_ext::quoted(t)).collect();
        format!("{INDENT}tags {}\n", quoted.join(" "))
    });
    let lines: String = fields.chain(deck).chain(tags).collect();
    format!("{NOTE} {{\n{lines}}}\n")
}

/// Comment block shown below the note in the editor.
pub fn help(nt: &NoteType, context: &str) -> String {
    let markup: Vec<&str> = nt.fields.iter().filter(|f| f.markup).map(|f| f.name.as_str()).collect();
    let lines = [
        String::new(),
        format!("// {context}"),
        format!("// Note type {} · fields with markup: {}", nt.slug, markup.join(", ")),
        "//   [base|ruby] → ruby/furigana   <<…>> → highlight   newline → line break".into(),
        "// Multi-line values: \"\"\" on its own line, then the lines, then \"\"\" (indentation is removed)."
            .into(),
        "// Optional, inside the block: deck \"…\" (overrides the file's deck), tags \"a\" \"b\"".into(),
        "// Empty fields are dropped. Save and quit to apply; empty every field to cancel.".into(),
    ];
    let mut lines = lines.to_vec();
    lines.extend(pitch_help(nt));
    lines.join("\n") + "\n"
}

fn pitch_help(nt: &NoteType) -> Option<String> {
    let pitch: Vec<String> = nt
        .fields
        .iter()
        .filter_map(|f| f.pitch_of.as_ref().map(|of| format!("{} (over {of})", f.name)))
        .collect();
    (!pitch.is_empty()).then(|| {
        format!(
            "// Pitch, optional: {}. One L/H per mora plus one for the particle after it, e.g. はし → \"LHL\"",
            pitch.join(", ")
        )
    })
}

/// Reads a note back from editor text. `Ok(None)` means "cancelled": no
/// field has a value.
pub fn parse(nt: &NoteType, text: &str, expected_id: Option<&str>) -> Result<Option<KdlNode>, SnippetError> {
    let doc = kdl_ext::parse_document(text, "note")?;
    let [node] = doc.nodes() else {
        return Err(SnippetError::NodeCount(doc.nodes().len()));
    };
    if kdl_ext::name(node) != NOTE {
        return Err(SnippetError::NotANote(kdl_ext::name(node).to_owned()));
    }

    let problems = note_problems(nt, node);
    if !problems.is_empty() {
        return Err(SnippetError::Problems(problems));
    }
    if let (Some(found), Some(expected)) = (kdl_ext::string_prop(node, "id"), expected_id)
        && found != expected
    {
        return Err(SnippetError::IdChanged { was: expected.to_owned(), now: found.to_owned() });
    }

    let mut node = node.clone();
    let block = node.children_mut().as_mut().ok_or(SnippetError::NoBlock)?;
    block.nodes_mut().retain(|child| first_string(child).is_none_or(|v| !v.trim().is_empty()));
    let has_field = block.nodes().iter().any(|child| nt.has_field(kdl_ext::name(child)));
    Ok(has_field.then_some(node))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kura::notetype::FieldDef;

    fn vocab() -> NoteType {
        NoteType {
            slug: "v".into(),
            name: "V".into(),
            fields: ["Word", "Notes", "Pitch"]
                .map(|name| FieldDef {
                    name: name.into(),
                    markup: name == "Notes",
                    pitch_of: (name == "Pitch").then(|| "Word".into()),
                })
                .to_vec(),
            dupe_key: vec!["Word".into()],
            summary: vec!["Word".into()],
            css: String::new(),
            templates: Vec::new(),
        }
    }

    #[test]
    fn generated_notes_parse_back() {
        let fields = vec![("Word".into(), "魔法".into()), ("Notes".into(), "a\nb".into())];
        let node = generate(&vocab(), &fields, Some("D"), &["t".into()]).unwrap();
        let text = note_text(&node);
        assert_eq!(
            text,
            "note {\n    Word \"魔法\"\n    Notes \"\"\"\n        a\n        b\n        \"\"\"\n    deck \"D\"\n    tags \"t\"\n}\n"
        );
        assert!(parse(&vocab(), &text, None).unwrap().is_some());
    }

    #[test]
    fn blank_note_means_cancel() {
        let text = blank(&vocab(), None, &[]) + &help(&vocab(), "x");
        assert!(parse(&vocab(), &text, None).unwrap().is_none());
    }

    #[test]
    fn rejects_unknown_fields_and_changed_ids() {
        assert!(parse(&vocab(), "note { Wort \"x\" }", None).is_err());
        assert!(parse(&vocab(), "note id=\"b\" { Word \"x\" }", Some("a")).is_err());
    }

    #[test]
    fn pitch_must_fit_the_reading() {
        assert!(parse(&vocab(), "note { Word \"はし\"; Pitch \"L-H-L\" }", None).is_ok());
        let err = parse(&vocab(), "note { Word \"はし\"; Pitch \"LH\" }", None).unwrap_err();
        assert!(err.to_string().starts_with("Pitch: pitch pattern \"LH\" has 2 points"), "{err}");
    }
}
