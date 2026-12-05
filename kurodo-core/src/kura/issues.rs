//! Validation of the whole kura. Problems are [`Issue`]s rather than early
//! returns, so a check reports all of them at once; [`crate::sync`] refuses
//! to run while there are errors.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::LazyLock;

use kdl::KdlNode;
use regex::Regex;

use super::deck_file::{DeckFile, HEADER_NAMES};
use super::notetype::NoteType;
use super::{Kura, Note};
use crate::kdl_ext;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct Issue {
    pub severity: Severity,
    /// File or note location, e.g. `decks/core.kdl:#3`.
    pub location: String,
    pub message: String,
}

impl Issue {
    fn error(location: impl Into<String>, message: impl Into<String>) -> Self {
        Self { severity: Severity::Error, location: location.into(), message: message.into() }
    }

    fn warning(location: impl Into<String>, message: impl Into<String>) -> Self {
        Self { severity: Severity::Warning, location: location.into(), message: message.into() }
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mark = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        write!(f, "{mark}: {}: {}", self.location, self.message)
    }
}

pub fn check(c: &Kura) -> Vec<Issue> {
    let notes = c.notes();
    [
        notetype_issues(c),
        c.files.iter().flat_map(|file| file_issues(c, file)).collect(),
        note_issues(c),
        duplicate_ids(&notes),
        duplicate_keys(c, &notes),
        missing_media(c, &notes),
    ]
    .concat()
}

// ----------------------------------------------------------- note types

/// Note types are told apart in Anki by name only, so two folders with the
/// same `name` would overwrite each other's templates and fields.
fn notetype_issues(c: &Kura) -> Vec<Issue> {
    let by_name = c.notetypes.values().fold(BTreeMap::<&str, Vec<&str>>::new(), |mut names, nt| {
        names.entry(nt.name.as_str()).or_default().push(nt.slug.as_str());
        names
    });
    by_name
        .into_iter()
        .filter(|(_, slugs)| slugs.len() > 1)
        .map(|(name, slugs)| {
            let folders: Vec<String> = slugs.iter().map(|s| format!("notetypes/{s}")).collect();
            Issue::error(
                folders.join(", "),
                format!("same Anki name {name:?}; give each note type its own `name`"),
            )
        })
        .collect()
}

// ---------------------------------------------------------------- files

fn file_issues(c: &Kura, file: &DeckFile) -> Vec<Issue> {
    let here = file.rel.display().to_string();
    let notetype = match file.notetype() {
        None => Some(Issue::error(&here, "missing `notetype \"…\"` line")),
        Some(slug) if !c.notetypes.contains_key(slug) => {
            let known: Vec<&str> = c.notetypes.keys().map(String::as_str).collect();
            Some(Issue::error(&here, format!("unknown notetype {slug:?} (have: {})", known.join(", "))))
        }
        Some(_) => None,
    };
    let mut seen = HashSet::new();
    let header = file.header_nodes().filter_map(|node| {
        let name = kdl_ext::name(node);
        let problem = match name {
            _ if !HEADER_NAMES.contains(&name) => {
                Err(format!("unknown top-level `{name}` (allowed: {}, note)", HEADER_NAMES.join(", ")))
            }
            _ if !seen.insert(name) => Err(format!("`{name}` appears twice")),
            "tags" => tag_args(node),
            _ => kdl_ext::single_string(node).map(drop).map_err(|e| e.to_string()),
        };
        let problem = problem.and_then(|()| kdl_ext::ensure_no_children(node).map_err(|e| e.to_string()));
        problem.err().map(|message| Issue::error(&here, message))
    });
    notetype.into_iter().chain(header).collect()
}

/// `tags "a" "b"`: one string per tag. Anki splits tags at whitespace, so
/// `tags "a b"` would reach Anki as two tags but stay one tag here, and every
/// sync would try to add it again.
fn tag_args(node: &KdlNode) -> Result<(), String> {
    for tag in kdl_ext::string_args(node).map_err(|e| e.to_string())? {
        if tag.trim().is_empty() {
            return Err("`tags`: empty tag".to_owned());
        }
        if tag.contains(char::is_whitespace) {
            let split: Vec<String> = tag.split_whitespace().map(|t| format!("{t:?}")).collect();
            return Err(format!(
                "`tags`: tag {tag:?} contains whitespace; Anki tags can't. Write one string per tag: tags {}",
                split.join(" ")
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- notes

fn note_issues(c: &Kura) -> Vec<Issue> {
    (0..c.files.len())
        .flat_map(|file| {
            let Some(nt) = c.notetype_of_file(file) else { return Vec::new() };
            let nodes = c.files[file].notes();
            c.notes_in(file)
                .into_iter()
                .zip(nodes)
                .flat_map(|(note, node)| {
                    note_problems(nt, node).into_iter().map(move |p| Issue::error(note.location(), p))
                })
                .collect()
        })
        .collect()
}

/// Structural problems of one `note` node, independent of its file.
/// Also used to validate notes written in the editor.
pub fn note_problems(nt: &NoteType, node: &KdlNode) -> Vec<String> {
    let entries = node.entries().iter().filter_map(|entry| match entry.name().map(|k| k.value()) {
        Some("id") if entry.value().as_string().is_some() => None,
        Some("id") => Some("id must be a quoted string: note id=\"…\"".to_owned()),
        Some(other) => Some(format!("unknown property {other}=… on `note`")),
        None => Some(format!("unexpected argument {} on `note`; fields go inside {{ … }}", entry.value())),
    });

    let mut seen = HashSet::new();
    let children = kdl_ext::children(node).iter().filter_map(|child| {
        let name = kdl_ext::name(child);
        let one_string = || kdl_ext::single_string(child).map(drop).map_err(|e| e.to_string());
        let shape: Result<(), String> = match name {
            _ if !seen.insert(name) => Err(format!("`{name}` appears twice")),
            "id" => Err("the id belongs on the note line: note id=\"…\" {".to_owned()),
            "tags" => tag_args(child),
            "deck" => one_string(),
            field if nt.has_field(field) => one_string(),
            other => Err(format!(
                "unknown field `{other}` for note type {} (fields: {})",
                nt.slug,
                nt.field_names().collect::<Vec<_>>().join(", ")
            )),
        };
        shape.and_then(|()| kdl_ext::ensure_no_children(child).map_err(|e| e.to_string())).err()
    });

    entries.chain(children).chain(pitch_problems(nt, node)).collect()
}

/// A pitch pattern must fit the reading it is drawn over.
fn pitch_problems(nt: &NoteType, node: &KdlNode) -> Vec<String> {
    let value = |name: &str| super::snippet::field_value(node, name).unwrap_or_default();
    nt.fields
        .iter()
        .filter_map(|f| f.pitch_of.as_deref().map(|reading| (f, reading)))
        .filter(|(f, _)| !value(&f.name).trim().is_empty())
        .filter_map(|(f, reading)| {
            crate::pitch::levels_for(value(&f.name), &crate::markup::to_plain(value(reading)))
                .err()
                .map(|e| format!("{}: {e}", f.name))
        })
        .collect()
}

// ----------------------------------------------------------- duplicates

fn duplicate_ids(notes: &[Note]) -> Vec<Issue> {
    group_by(notes, |note| note.id.clone())
        .into_iter()
        .filter(|(_, group)| group.len() > 1)
        .map(|(id, group)| Issue::error(locations(&group), format!("duplicate id {id:?}")))
        .collect()
}

fn duplicate_keys(c: &Kura, notes: &[Note]) -> Vec<Issue> {
    let key = |note: &Note| {
        let values: Vec<&str> = c.notetype(note).dupe_key.iter().map(|f| note.field(f).trim()).collect();
        Some((note.notetype.clone(), values.join(" / ")))
    };
    group_by(notes, key)
        .into_iter()
        .filter(|(_, group)| group.len() > 1)
        .map(|((slug, key), group)| Issue::warning(locations(&group), format!("duplicate {slug} {key}")))
        .collect()
}

/// Groups notes by a key, skipping notes without one.
fn group_by<K: Ord>(notes: &[Note], key: impl Fn(&Note) -> Option<K>) -> BTreeMap<K, Vec<&Note>> {
    notes.iter().fold(BTreeMap::new(), |mut groups, note| {
        if let Some(k) = key(note) {
            groups.entry(k).or_insert_with(Vec::new).push(note);
        }
        groups
    })
}

fn locations(notes: &[&Note]) -> String {
    notes.iter().map(|n| n.location()).collect::<Vec<_>>().join(", ")
}

// ---------------------------------------------------------------- media

static MEDIA_REF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"src="([^"]+)"|\[sound:([^\]]+)\]"#).unwrap());

/// Media referenced from fields (`<img src="…">`, `[sound:…]`) but missing
/// from `media/`.
fn missing_media(c: &Kura, notes: &[Note]) -> Vec<Issue> {
    let have: HashSet<String> = c
        .media_files()
        .unwrap_or_default()
        .iter()
        .filter_map(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    notes
        .iter()
        .flat_map(|note| {
            let referenced: Vec<String> = note
                .fields
                .iter()
                .flat_map(|(_, value)| MEDIA_REF.captures_iter(value))
                .filter_map(|cap| cap.get(1).or(cap.get(2)).map(|m| m.as_str().to_owned()))
                .filter(|name| !name.contains("://"))
                .collect();
            referenced
                .into_iter()
                .filter(|name| !have.contains(name))
                .map(|name| Issue::warning(note.location(), format!("media file {name:?} is not in media/")))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags_node(text: &str) -> KdlNode {
        kdl_ext::parse_document(text, "test").unwrap().nodes()[0].clone()
    }

    #[test]
    fn tags_are_one_string_each() {
        assert!(tag_args(&tags_node(r#"tags "anime::x" "genre::y""#)).is_ok());
        let err = tag_args(&tags_node(r#"tags "anime::x genre::y""#)).unwrap_err();
        assert!(err.contains(r#"tags "anime::x" "genre::y""#), "{err}");
        assert!(tag_args(&tags_node(r#"tags "a" " ""#)).is_err());
    }
}
