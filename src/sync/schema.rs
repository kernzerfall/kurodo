//! Planning note type changes: fields, templates and CSS.

use crate::kura::{NoteType, Template};

use super::plan::{Change, Plan};
use super::state::ModelState;

/// What it takes to make Anki's version of `nt` match the kura.
/// `None` means Anki doesn't have the note type yet.
pub fn plan(nt: &NoteType, anki: Option<&ModelState>) -> Plan {
    let Some(anki) = anki else {
        return Plan { changes: vec![Change::CreateModel(nt.clone())], ..Plan::default() };
    };
    let model = || nt.name.clone();
    let wanted = nt.anki_fields();

    let add_fields =
        wanted.iter().filter(|field| !anki.fields.contains(field)).enumerate().map(|(i, field)| {
            Change::AddField { model: model(), field: field.clone(), index: anki.fields.len() + i }
        });

    let add_templates = nt
        .templates
        .iter()
        .filter(|t| !anki.templates.contains_key(&t.name))
        .map(|t| Change::AddTemplate { model: model(), template: t.clone() });

    let changed_templates: Vec<Template> = nt
        .templates
        .iter()
        .filter(|t| anki.templates.get(&t.name).is_some_and(|s| s.front != t.front || s.back != t.back))
        .cloned()
        .collect();
    let update_templates = (!changed_templates.is_empty())
        .then(|| Change::UpdateTemplates { model: model(), templates: changed_templates });

    let update_styling =
        (anki.css != nt.css).then(|| Change::UpdateStyling { model: model(), css: nt.css.clone() });

    let extra_fields: Vec<&str> =
        anki.fields.iter().filter(|f| !wanted.contains(f)).map(String::as_str).collect();
    let extra_templates: Vec<&str> = anki
        .templates
        .keys()
        .filter(|name| !nt.templates.iter().any(|t| &t.name == *name))
        .map(String::as_str)
        .collect();
    let warnings = [
        (!extra_fields.is_empty())
            .then(|| format!("{}: fields only in Anki, left alone: {}", nt.name, extra_fields.join(", "))),
        (!extra_templates.is_empty()).then(|| {
            format!("{}: templates only in Anki, left alone: {}", nt.name, extra_templates.join(", "))
        }),
    ];

    Plan {
        changes: add_fields.chain(add_templates).chain(update_templates).chain(update_styling).collect(),
        warnings: warnings.into_iter().flatten().collect(),
        unchanged: 0,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::anki::TemplateSides;
    use crate::kura::notetype::FieldDef;

    fn nt() -> NoteType {
        NoteType {
            slug: "v".into(),
            name: "V".into(),
            fields: vec![FieldDef { name: "Word".into(), markup: false, pitch_of: None }],
            dupe_key: vec!["Word".into()],
            summary: vec!["Word".into()],
            css: "css".into(),
            templates: vec![Template { name: "A".into(), front: "f".into(), back: "b".into() }],
        }
    }

    #[test]
    fn missing_model_is_created() {
        assert!(matches!(plan(&nt(), None).changes[..], [Change::CreateModel(_)]));
    }

    #[test]
    fn up_to_date_model_needs_nothing() {
        let anki = ModelState {
            fields: vec!["Word".into(), "ID".into()],
            templates: BTreeMap::from([("A".into(), TemplateSides { front: "f".into(), back: "b".into() })]),
            css: "css".into(),
        };
        let result = plan(&nt(), Some(&anki));
        assert!(result.changes.is_empty() && result.warnings.is_empty());
    }

    #[test]
    fn differences_become_changes_and_warnings() {
        let anki = ModelState {
            fields: vec!["Word".into(), "Old".into()],
            templates: BTreeMap::from([("A".into(), TemplateSides { front: "x".into(), back: "b".into() })]),
            css: "old".into(),
        };
        let result = plan(&nt(), Some(&anki));
        let shown: Vec<String> = result.changes.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["+ field V › ID", "~ templates V › A", "~ styling V"]);
        assert_eq!(result.warnings.len(), 1);
    }
}
