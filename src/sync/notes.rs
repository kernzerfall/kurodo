//! Planning note changes for one note type.
//!
//! Kura notes are matched to Anki notes by id. A kura note
//! without a match may *adopt* an Anki note that has no id yet but the same
//! duplicate key (e.g. notes imported from an .apkg before using kurodo).

use std::collections::HashMap;

use crate::kura::{NoteType, depot};

use super::Rendered;
use super::plan::{Change, NoteUpdate, Plan};
use super::state::AnkiNote;

pub fn plan(nt: &NoteType, depot: &str, wanted: &[Rendered], anki: &[AnkiNote], prune: bool) -> Plan {
    let mut by_id: HashMap<&str, &AnkiNote> = anki.iter().filter_map(|a| Some((a.id()?, a))).collect();
    let mut without_id: HashMap<Vec<String>, &AnkiNote> = HashMap::new();
    for note in anki.iter().filter(|a| a.id().is_none()) {
        without_id.entry(anki_key(nt, note)).or_insert(note);
    }

    let mut plan = Plan::default();
    let unreadable: usize = anki.iter().map(|a| a.unreadable_cards).sum();
    if unreadable > 0 {
        plan.warnings.push(format!(
            "{}: Anki could not load {unreadable} card(s), probably because their deck was deleted; \
             sync moves those of kura notes back into their deck (Tools → Check Database in Anki also repairs them)",
            nt.name
        ));
    }
    for note in wanted {
        let matched = match by_id.remove(note.id.as_str()) {
            Some(existing) => Some((existing, false)),
            None => without_id.remove(&note.key(nt)).map(|existing| (existing, true)),
        };
        match matched {
            None => plan.changes.push(Change::AddNote(note.clone())),
            Some((existing, adopted)) => match diff(note, existing, adopted) {
                Some(update) => plan.changes.push(Change::UpdateNote(update)),
                None => plan.unchanged += 1,
            },
        }
    }

    let label = |a: &AnkiNote| {
        let first = nt.fields.first().and_then(|f| a.field(&f.name)).unwrap_or("?");
        format!("{first} ({})", a.id().unwrap_or("no id"))
    };
    // Unmatched notes with an id are orphans only if they live in this kura's
    // decks; elsewhere they belong to another kura (or predate its name).
    let (mut orphans, elsewhere): (Vec<&AnkiNote>, Vec<&AnkiNote>) = by_id
        .into_values()
        .partition(|a| !a.decks.is_empty() && a.decks.iter().all(|deck| depot::contains(depot, deck)));
    orphans.sort_by_key(|a| a.nid);
    if !orphans.is_empty() {
        let labels: Vec<(u64, String)> = orphans.iter().map(|a| (a.nid, label(a))).collect();
        match prune {
            true => plan.changes.push(Change::DeleteNotes { model: nt.name.clone(), notes: labels }),
            false => plan.warnings.push(format!(
                "{} note(s) in Anki are no longer in the kura (sync --prune deletes them): {}",
                labels.len(),
                labels.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>().join(", ")
            )),
        }
    }
    if !elsewhere.is_empty() {
        plan.warnings.push(format!(
            "{}: {} note(s) with ids from outside kura {depot} (another kura?), left alone",
            nt.name,
            elsewhere.len()
        ));
    }
    if !without_id.is_empty() {
        plan.warnings.push(format!(
            "{}: {} note(s) without id (made in Anki?), left alone",
            nt.name,
            without_id.len()
        ));
    }
    plan
}

fn anki_key(nt: &NoteType, note: &AnkiNote) -> Vec<String> {
    nt.dupe_key.iter().map(|f| note.field(f).unwrap_or_default().to_owned()).collect()
}

/// What differs between the wanted note and its Anki copy, if anything.
fn diff(wanted: &Rendered, existing: &AnkiNote, adopted: bool) -> Option<NoteUpdate> {
    let fields: Vec<(String, String)> = wanted
        .fields
        .iter()
        // A field Anki doesn't have yet counts as empty: a newly added
        // optional field doesn't update every note.
        .filter(|(name, value)| existing.field(name).unwrap_or_default() != value)
        .cloned()
        .collect();
    let add_tags: Vec<String> = wanted.tags.iter().filter(|t| !existing.tags.contains(t)).cloned().collect();
    // Unreadable cards are moved too: changeDeck also repairs a missing deck.
    let move_to = (existing.unreadable_cards > 0
        || existing.decks.iter().any(|deck| !depot::same_deck(deck, &wanted.deck)))
    .then(|| (existing.cards.clone(), wanted.deck.clone()));

    let changed = !fields.is_empty() || !add_tags.is_empty() || move_to.is_some();
    changed.then(|| NoteUpdate {
        nid: existing.nid,
        label: wanted.label.clone(),
        adopted,
        fields,
        add_tags,
        move_to,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::kura::notetype::FieldDef;

    fn nt() -> NoteType {
        NoteType {
            slug: "v".into(),
            name: "V".into(),
            fields: vec![FieldDef { name: "Word".into(), markup: false, pitch_of: None }],
            dupe_key: vec!["Word".into()],
            summary: vec!["Word".into()],
            css: String::new(),
            templates: Vec::new(),
        }
    }

    fn wanted(id: &str, word: &str) -> Rendered {
        Rendered {
            id: id.into(),
            model: "V".into(),
            deck: "dep::D".into(),
            tags: vec!["t".into()],
            fields: vec![("Word".into(), word.into()), ("ID".into(), id.into())],
            label: word.into(),
        }
    }

    fn in_anki(nid: u64, id: &str, word: &str) -> AnkiNote {
        AnkiNote {
            nid,
            fields: HashMap::from([("Word".into(), word.into()), ("ID".into(), id.into())]),
            tags: vec!["t".into(), "leech".into()],
            cards: vec![nid * 10],
            decks: BTreeSet::from(["dep::D".into()]),
            unreadable_cards: 0,
        }
    }

    #[test]
    fn matching_notes_are_unchanged() {
        let result = plan(&nt(), "dep", &[wanted("a", "x")], &[in_anki(1, "a", "x")], false);
        assert!(result.changes.is_empty());
        assert_eq!(result.unchanged, 1);
    }

    #[test]
    fn adds_updates_adopts_and_reports_orphans() {
        let repo = [wanted("a", "new"), wanted("b", "b"), wanted("c", "adoptee")];
        let anki = [in_anki(1, "a", "old"), in_anki(2, "", "adoptee"), in_anki(3, "gone", "z")];
        let result = plan(&nt(), "dep", &repo, &anki, false);
        let shown: Vec<String> = result.changes.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["~ note new: Word", "+ note b → dep::D", "~ adopt adoptee: ID"]);
        assert_eq!(result.warnings.len(), 1, "orphan warning: {:?}", result.warnings);
    }

    #[test]
    fn prune_deletes_orphans_and_moves_follow_deck() {
        let mut moved = in_anki(1, "a", "x");
        moved.decks = BTreeSet::from(["dep::Other".into()]);
        let result = plan(&nt(), "dep", &[wanted("a", "x")], &[moved, in_anki(2, "gone", "z")], true);
        let shown: Vec<String> = result.changes.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["~ note x: → dep::D", "- delete 1 V note(s): z (gone)"]);
    }

    #[test]
    fn prune_never_touches_other_depots() {
        let mut foreign = in_anki(2, "theirs", "z");
        foreign.decks = BTreeSet::from(["other-kura::D".into()]);
        let result = plan(&nt(), "dep", &[wanted("a", "x")], &[in_anki(1, "a", "x"), foreign], true);
        assert!(result.changes.is_empty(), "{:?}", result.changes);
        assert!(result.warnings[0].contains("outside kura dep"), "{:?}", result.warnings);
    }

    #[test]
    fn deck_case_differences_are_no_move() {
        let mut existing = in_anki(1, "a", "x");
        existing.decks = BTreeSet::from(["DEP::d".into()]);
        let result = plan(&nt(), "dep", &[wanted("a", "x")], &[existing], false);
        assert!(result.changes.is_empty(), "{:?}", result.changes);
    }

    #[test]
    fn unreadable_cards_are_moved_and_reported() {
        let mut broken = in_anki(1, "a", "x");
        broken.decks.clear();
        broken.unreadable_cards = 1;
        let result = plan(&nt(), "dep", &[wanted("a", "x")], &[broken], false);
        let shown: Vec<String> = result.changes.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["~ note x: → dep::D"]);
        assert!(result.warnings[0].contains("could not load 1 card"), "{:?}", result.warnings);
    }
}
