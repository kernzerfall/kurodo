//! Helpers around the `kdl` crate: readable parse errors, strict accessors
//! for node arguments, and writing values the way kura files are
//! formatted.

use std::fmt::Write as _;

use kdl::{KdlDocument, KdlEntry, KdlError, KdlNode, KdlValue};

use crate::error::{Diagnostic, Error, Location, NodeError, ParseError};

/// Indentation of one nesting level in generated KDL.
pub const INDENT: &str = "    ";

// ------------------------------------------------------------------ parsing

/// Parses a KDL v2 document; errors read like `decks/core.kdl:12:5: …`.
pub fn parse_document(text: &str, origin: &str) -> Result<KdlDocument, ParseError> {
    KdlDocument::parse_v2(text).map_err(|err| describe(&err, text, origin))
}

/// Parses a single node from generated text.
pub fn parse_node(text: &str) -> Result<KdlNode, Error> {
    let mut doc = parse_document(text, "<generated>")?;
    if doc.nodes().len() != 1 {
        return Err(Error::GeneratedNode { text: text.to_owned() });
    }
    Ok(doc.nodes_mut().remove(0))
}

fn describe(err: &KdlError, text: &str, origin: &str) -> ParseError {
    let diagnostics = err
        .diagnostics
        .iter()
        .map(|d| {
            let what = d.message.as_deref().or(d.label.as_deref()).unwrap_or("syntax error");
            let help = d.help.as_ref().map(|h| format!(" ({h})")).unwrap_or_default();
            Diagnostic { at: location(origin, text, d.span.offset()), message: format!("{what}{help}") }
        })
        .collect();
    ParseError { origin: origin.to_owned(), diagnostics }
}

/// `origin:line:column` for a byte offset into `text`.
pub fn location(origin: &str, text: &str, offset: usize) -> Location {
    let before = text.get(..offset.min(text.len())).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    Location { origin: origin.to_owned(), line, column }
}

// ---------------------------------------------------------------- accessors

pub fn name(node: &KdlNode) -> &str {
    node.name().value()
}

/// All positional arguments of `node`, which must be strings. Properties are
/// rejected.
pub fn string_args(node: &KdlNode) -> Result<Vec<&str>, NodeError> {
    node.entries()
        .iter()
        .map(|entry| match entry.name() {
            Some(key) => Err(NodeError::UnexpectedProperty {
                node: name(node).to_owned(),
                key: key.value().to_owned(),
            }),
            None => entry.value().as_string().ok_or_else(|| NodeError::NotAString {
                node: name(node).to_owned(),
                value: entry.value().to_string(),
            }),
        })
        .collect()
}

/// The one string argument of `node`, e.g. `deck "Languages"`.
pub fn single_string(node: &KdlNode) -> Result<&str, NodeError> {
    match string_args(node)?[..] {
        [value] => Ok(value),
        _ => Err(NodeError::NotOneString { node: name(node).to_owned() }),
    }
}

pub fn children(node: &KdlNode) -> &[KdlNode] {
    node.children().map(KdlDocument::nodes).unwrap_or(&[])
}

pub fn ensure_no_children(node: &KdlNode) -> Result<(), NodeError> {
    match children(node).is_empty() {
        true => Ok(()),
        false => Err(NodeError::HasChildren { node: name(node).to_owned() }),
    }
}

/// Checks that `node` has only properties from `allowed` and no arguments.
pub fn ensure_only_props(node: &KdlNode, allowed: &[&str]) -> Result<(), NodeError> {
    node.entries().iter().try_for_each(|entry| match entry.name() {
        None => Err(NodeError::UnexpectedArgument {
            node: name(node).to_owned(),
            value: entry.value().to_string(),
        }),
        Some(key) if !allowed.contains(&key.value()) => Err(NodeError::UnknownProperty {
            node: name(node).to_owned(),
            key: key.value().to_owned(),
            known: allowed.iter().map(|&k| k.to_owned()).collect(),
        }),
        Some(_) => Ok(()),
    })
}

pub fn bool_prop(node: &KdlNode, key: &str) -> Result<Option<bool>, NodeError> {
    node.get(key)
        .map(|value| value.as_bool().ok_or_else(|| NodeError::NotABool { key: key.to_owned() }))
        .transpose()
}

/// The string value of property `key`, if present and a string.
pub fn string_prop<'a>(node: &'a KdlNode, key: &str) -> Option<&'a str> {
    node.get(key).and_then(KdlValue::as_string)
}

// ------------------------------------------------------------------ writing

/// A node name as written: bare when that is unambiguous (`Word`,
/// `例文`), else quoted (`"Front Side"`, `"1st"`).
pub fn identifier(name: &str) -> String {
    let bare = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c))
        && !["true", "false", "null", "inf", "nan"].contains(&name);
    match bare {
        true => name.to_owned(),
        false => quoted(name),
    }
}

/// A single-line KDL string literal: `"text"` with escapes.
pub fn quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => write!(out, "\\u{{{:x}}}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A string literal for a value of a node indented by `depth` levels.
///
/// Single-line text becomes `"…"`. Multi-line text becomes a `"""` block
/// whose lines (and closing quotes) sit one level deeper than the node;
/// KDL strips that indentation again when reading.
pub fn literal(s: &str, depth: usize) -> String {
    let s = s.trim_matches('\n');
    if !s.contains('\n') {
        return quoted(s);
    }
    let pad = INDENT.repeat(depth + 1);
    let body: String = s
        .lines()
        .map(|line| match line.trim().is_empty() {
            true => "\n".to_owned(),
            false => format!("{pad}{}\n", escape_multiline(line)),
        })
        .collect();
    format!("\"\"\"\n{body}{pad}\"\"\"")
}

/// Escapes for the inside of a `"""` string: backslashes always, quotes only
/// where they would otherwise close the string.
fn escape_multiline(line: &str) -> String {
    let line = line.replace('\\', "\\\\");
    let line = match line.contains("\"\"\"") {
        true => line.replace('"', "\\\""),
        false => line,
    };
    line.chars()
        .map(|c| match c {
            '\t' => "\t".to_owned(),
            c if c.is_control() => format!("\\u{{{:x}}}", c as u32),
            c => c.to_string(),
        })
        .collect()
}

/// A property entry `key="value"`, formatted with a leading space.
pub fn string_prop_entry(key: &str, value: &str) -> KdlEntry {
    let node = parse_node(&format!("x {key}={}", quoted(value))).expect("valid generated KDL");
    node.entries()[0].clone()
}

/// Appends `child` to `parent`'s `{ … }` block, indented one level, making
/// sure the previous child ends its line first.
pub fn push_child(parent: &mut KdlNode, mut child: KdlNode) {
    if let Some(format) = child.format_mut() {
        format.leading = INDENT.to_owned();
        format.terminator = "\n".to_owned();
    }
    let block = parent.ensure_children();
    end_last_line(block);
    block.nodes_mut().push(child);
}

/// Ensures the last node of `doc` is followed by a newline, so a node pushed
/// after it starts on its own line.
pub fn end_last_line(doc: &mut KdlDocument) {
    if let Some(format) = doc.nodes_mut().last_mut().and_then(KdlNode::format_mut)
        && !format.terminator.contains('\n')
        && !format.trailing.contains('\n')
    {
        format.terminator = "\n".to_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_back(literal: &str) -> String {
        let node = parse_node(&format!("x {literal}")).unwrap();
        node.get(0).unwrap().as_string().unwrap().to_owned()
    }

    #[test]
    fn literals_round_trip() {
        let samples = [
            "plain",
            "with \"quotes\" and \\ backslash",
            "line one\nline two",
            "  indented\n\nafter blank",
            "has \"\"\" inside\nand more",
            "back\\slash\nin block",
            "[漢字|かな]に<<触れる>>\n[目|め]に触れる: が → stimulus",
        ];
        for s in samples {
            assert_eq!(read_back(&literal(s, 1)), s, "literal: {}", literal(s, 1));
        }
    }

    #[test]
    fn identifiers_are_quoted_when_needed() {
        for name in ["Word", "例文", "Front Side", "1st", "null", "a{b}", "x=y"] {
            let node = parse_node(&format!("{} \"v\"", identifier(name))).unwrap();
            assert_eq!(super::name(&node), name);
        }
        assert_eq!(identifier("Word"), "Word");
        assert_eq!(identifier("Front Side"), "\"Front Side\"");
    }

    #[test]
    fn locations_are_one_based() {
        assert_eq!(location("f", "ab\ncd", 4).to_string(), "f:2:2");
    }
}
