//! Note types: one folder per type under `notetypes/`, holding a
//! `notetype.kdl` plus the HTML templates and CSS it names.
//!
//! ```kdl
//! name "Vocab v1"
//!
//! fields {
//!     Word
//!     Reading
//!     Pitch pitch-of="Reading"
//!     Example markup=#true
//! }
//! dupe-key Word
//! summary Word
//! css "../_shared/base.css" "style.css"
//!
//! template "JP → Bedeutung" {
//!     front "jp-front.html"
//!     back "jp-back.html"
//! }
//! ```

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use kdl::KdlNode;

use crate::kdl_ext;

pub const SPEC_FILE: &str = "notetype.kdl";

/// Hidden Anki field that links an Anki note to its source note.
pub const ID_FIELD: &str = "ID";

/// Names inside a `note { … }` block that are not fields.
pub const RESERVED_NAMES: [&str; 3] = ["id", "deck", "tags"];

#[derive(Debug, Clone)]
pub struct NoteType {
    /// Folder name; what deck files refer to with `notetype "…"`.
    pub slug: String,
    /// Name of the note type in Anki.
    pub name: String,
    pub fields: Vec<FieldDef>,
    /// Fields whose values together identify duplicates (and adopt notes
    /// that exist in Anki without an id).
    pub dupe_key: Vec<String>,
    /// Fields shown in lists.
    pub summary: Vec<String>,
    /// All CSS files concatenated.
    pub css: String,
    pub templates: Vec<Template>,
}

#[derive(Debug, Clone)]
pub struct FieldDef {
    pub name: String,
    /// Whether [`crate::markup`] rules apply to this field.
    pub markup: bool,
    /// `pitch-of="Reading"`: the field holds an L/H pitch pattern that is
    /// drawn as a graph over the named field (see [`crate::pitch`]).
    pub pitch_of: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub name: String,
    pub front: String,
    pub back: String,
}

impl NoteType {
    pub fn field_names(&self) -> impl Iterator<Item = &str> {
        self.fields.iter().map(|f| f.name.as_str())
    }

    pub fn field(&self, name: &str) -> Option<&FieldDef> {
        self.fields.iter().find(|f| f.name == name)
    }

    pub fn has_field(&self, name: &str) -> bool {
        self.field(name).is_some()
    }

    /// The field that names what a note is about (e.g. `Word`): the first
    /// `dupe-key` field. `kurodo add` checks it for notes that already exist.
    pub fn main_field(&self) -> &str {
        self.dupe_key.first().or(self.fields.first().map(|f| &f.name)).map_or("", String::as_str)
    }

    /// Field names as created in Anki: ours plus the hidden id field.
    pub fn anki_fields(&self) -> Vec<String> {
        self.field_names().chain([ID_FIELD]).map(str::to_owned).collect()
    }
}

/// Loads every `notetypes/*/notetype.kdl`, keyed by folder name.
pub fn load_all(dir: &Path) -> Result<BTreeMap<String, NoteType>> {
    let mut found = BTreeMap::new();
    if !dir.is_dir() {
        return Ok(found);
    }
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.join(SPEC_FILE).is_file() {
            let nt = load(&path)?;
            found.insert(nt.slug.clone(), nt);
        }
    }
    Ok(found)
}

pub fn load(dir: &Path) -> Result<NoteType> {
    let slug = dir.file_name().context("note type folder has no name")?.to_string_lossy().into_owned();
    let origin = format!("notetypes/{slug}/{SPEC_FILE}");
    let text = read(&dir.join(SPEC_FILE))?;
    let doc = kdl_ext::parse_document(&text, &origin)?;

    let mut spec = Spec::default();
    for node in doc.nodes() {
        read_setting(&mut spec, node)
            .with_context(|| kdl_ext::location(&origin, &text, node.span().offset()))?;
    }
    spec.validate().with_context(|| origin.clone())?;

    let css: Vec<String> = spec.css.iter().map(|file| read(&dir.join(file))).collect::<Result<_>>()?;
    let templates = spec
        .templates
        .iter()
        .map(|t| {
            Ok(Template {
                name: t.name.clone(),
                front: read(&dir.join(&t.front))?,
                back: read(&dir.join(&t.back))?,
            })
        })
        .collect::<Result<_>>()?;
    // Defaults: the first text fields (a pitch pattern alone says little).
    let first_fields = |n: usize| {
        spec.fields.iter().filter(|f| f.pitch_of.is_none()).take(n).map(|f| f.name.clone()).collect()
    };

    Ok(NoteType {
        dupe_key: spec.dupe_key.clone().unwrap_or_else(|| first_fields(1)),
        summary: spec.summary.clone().unwrap_or_else(|| first_fields(3)),
        name: spec.name.context("missing `name`")?,
        fields: spec.fields,
        slug,
        css: css.join("\n"),
        templates,
    })
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

// ----------------------------------------------------------- notetype.kdl

#[derive(Default)]
struct Spec {
    name: Option<String>,
    fields: Vec<FieldDef>,
    dupe_key: Option<Vec<String>>,
    summary: Option<Vec<String>>,
    css: Vec<String>,
    templates: Vec<TemplateSpec>,
}

struct TemplateSpec {
    name: String,
    front: String,
    back: String,
}

fn owned(values: Vec<&str>) -> Vec<String> {
    values.into_iter().map(str::to_owned).collect()
}

fn read_setting(spec: &mut Spec, node: &KdlNode) -> Result<()> {
    match kdl_ext::name(node) {
        "name" => spec.name = Some(kdl_ext::single_string(node)?.to_owned()),
        "fields" => spec.fields = read_fields(node)?,
        "dupe-key" => spec.dupe_key = Some(owned(kdl_ext::string_args(node)?)),
        "summary" => spec.summary = Some(owned(kdl_ext::string_args(node)?)),
        "css" => spec.css = owned(kdl_ext::string_args(node)?),
        "template" => spec.templates.push(read_template(node)?),
        other => bail!("unknown setting `{other}` (known: name, fields, dupe-key, summary, css, template)"),
    }
    Ok(())
}

/// `fields { Word; Example markup=#true }`: one child node per field.
fn read_fields(node: &KdlNode) -> Result<Vec<FieldDef>> {
    kdl_ext::ensure_only_props(node, &[])?;
    kdl_ext::children(node)
        .iter()
        .map(|field| {
            kdl_ext::ensure_only_props(field, &["markup", "pitch-of"])?;
            kdl_ext::ensure_no_children(field)?;
            Ok(FieldDef {
                name: kdl_ext::name(field).to_owned(),
                markup: kdl_ext::bool_prop(field, "markup")?.unwrap_or(false),
                pitch_of: kdl_ext::string_prop(field, "pitch-of").map(str::to_owned),
            })
        })
        .collect()
}

/// `template "Name" { front "a.html"; back "b.html" }`
fn read_template(node: &KdlNode) -> Result<TemplateSpec> {
    let name = kdl_ext::single_string(node)?.to_owned();
    let mut sides = BTreeMap::new();
    for side in kdl_ext::children(node) {
        match kdl_ext::name(side) {
            key @ ("front" | "back") => sides.insert(key, kdl_ext::single_string(side)?.to_owned()),
            other => bail!("template {name:?}: unknown key `{other}` (known: front, back)"),
        };
    }
    let mut take = |key| sides.remove(key).with_context(|| format!("template {name:?}: missing `{key}`"));
    Ok(TemplateSpec { front: take("front")?, back: take("back")?, name })
}

impl Spec {
    fn validate(&self) -> Result<()> {
        ensure!(!self.fields.is_empty(), "`fields` must list at least one field");
        ensure!(!self.templates.is_empty(), "at least one `template` is needed");

        let names: Vec<&str> = self.fields.iter().map(|f| f.name.as_str()).collect();
        for name in &names {
            ensure!(
                *name != ID_FIELD && !RESERVED_NAMES.contains(&name.to_lowercase().as_str()),
                "field name {name:?} is reserved"
            );
        }
        ensure_unique("field", names.iter().copied())?;
        for field in &self.fields {
            let Some(target) = &field.pitch_of else { continue };
            let name = &field.name;
            ensure!(!field.markup, "field {name:?}: `pitch-of` and `markup` don't go together");
            ensure!(target != name, "field {name:?}: `pitch-of` must name another field");
            let target_def = self.fields.iter().find(|f| f.name == *target);
            ensure!(target_def.is_some(), "field {name:?}: `pitch-of` names unknown field {target:?}");
            ensure!(
                target_def.is_some_and(|t| t.pitch_of.is_none()),
                "field {name:?}: `pitch-of` must name a text field, not another pitch field"
            );
        }
        ensure_unique("template", self.templates.iter().map(|t| t.name.as_str()))?;

        let lists = [("dupe-key", &self.dupe_key), ("summary", &self.summary)];
        for (list, fields) in lists {
            for field in fields.iter().flatten() {
                ensure!(names.contains(&field.as_str()), "`{list}` names unknown field {field:?}");
            }
        }
        Ok(())
    }
}

fn ensure_unique<'a>(what: &str, names: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    names.into_iter().try_for_each(|name| {
        ensure!(seen.insert(name), "{what} {name:?} is defined twice");
        Ok(())
    })
}
