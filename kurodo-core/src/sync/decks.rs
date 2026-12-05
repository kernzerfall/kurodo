//! Deck housekeeping: create the decks notes go to, and delete decks of the
//! kura that the sync leaves empty (e.g. after a deck was renamed).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::kura::depot;

use super::plan::{Change, Plan};

/// Create the decks that new or moved notes go to, if Anki lacks them.
/// Anki ignores case in deck names, so `Anime` exists when `anime` does.
pub fn create_plan(note_changes: &[Change], existing: &[String]) -> Plan {
    let targets: BTreeMap<String, &str> = note_changes
        .iter()
        .filter_map(|change| match change {
            Change::AddNote(note) => Some(note.deck.as_str()),
            Change::UpdateNote(update) => update.move_to.as_ref().map(|(_, deck)| deck.as_str()),
            _ => None,
        })
        .filter(|deck| !existing.iter().any(|e| depot::same_deck(e, deck)))
        .map(|deck| (deck.to_lowercase(), deck))
        .collect();
    let changes = targets.into_values().map(|deck| Change::CreateDeck(deck.to_owned())).collect();
    Plan { changes, ..Plan::default() }
}

/// Delete decks of the kura that will hold no cards once `note_changes` are applied.
///
/// `deck_cards` are the kura's decks (without its root deck) with
/// the cards Anki finds in each, subdecks included. A deck is kept if the
/// kura names it or a deck below it (`keep`), if notes are added or moved
/// into it, or if any of its cards stays. `gone` are cards of deleted notes.
/// Only the topmost empty deck of a branch is listed: deleting it takes the
/// empty subdecks along.
pub fn delete_plan(
    deck_cards: &BTreeMap<String, Vec<u64>>,
    keep: &BTreeSet<String>,
    note_changes: &[Change],
    gone: &HashSet<u64>,
) -> Plan {
    let mut moved: HashMap<u64, &str> = HashMap::new();
    let mut targets: Vec<&str> = keep.iter().map(String::as_str).collect();
    for change in note_changes {
        match change {
            Change::AddNote(note) => targets.push(&note.deck),
            Change::UpdateNote(update) => {
                if let Some((cards, deck)) = &update.move_to {
                    targets.push(deck);
                    moved.extend(cards.iter().map(|&card| (card, deck.as_str())));
                }
            }
            _ => {}
        }
    }

    let empty: Vec<&String> = deck_cards
        .iter()
        .filter(|(deck, cards)| {
            !targets.iter().any(|target| depot::at_or_below(deck, target))
                && cards.iter().all(|card| gone.contains(card) || moved.contains_key(card))
        })
        .map(|(deck, _)| deck)
        .collect();
    let changes = empty
        .iter()
        .filter(|deck| !empty.iter().any(|parent| parent != *deck && depot::at_or_below(parent, deck)))
        .map(|deck| Change::DeleteDeck((*deck).clone()))
        .collect();
    Plan { changes, ..Plan::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::plan::NoteUpdate;

    fn decks(entries: &[(&str, &[u64])]) -> BTreeMap<String, Vec<u64>> {
        entries.iter().map(|(deck, cards)| ((*deck).to_owned(), cards.to_vec())).collect()
    }

    fn move_cards(cards: &[u64], to: &str) -> Change {
        Change::UpdateNote(NoteUpdate { move_to: Some((cards.to_vec(), to.into())), ..NoteUpdate::default() })
    }

    fn deleted(plan: &Plan) -> Vec<String> {
        plan.changes.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn existing_decks_match_regardless_of_case() {
        let add = |deck: &str| move_cards(&[1], deck);
        let plan = create_plan(
            &[add("dep::Anime::X"), add("dep::anime::x"), add("dep::New")],
            &["dep::anime::X".into()],
        );
        assert_eq!(deleted(&plan), ["+ deck dep::New"]);
    }

    #[test]
    fn renamed_deck_is_deleted_once_its_cards_move() {
        let anki = decks(&[("dep::Old", &[1, 2]), ("dep::New", &[])]);
        let keep = BTreeSet::from(["dep::New".to_owned()]);
        let plan = delete_plan(&anki, &keep, &[move_cards(&[1, 2], "dep::New")], &HashSet::new());
        assert_eq!(deleted(&plan), ["- deck dep::Old (empty)"]);
    }

    #[test]
    fn decks_with_remaining_cards_or_kura_decks_below_stay() {
        let anki = decks(&[
            ("dep::Mixed", &[1, 2]),
            ("dep::Anime", &[]),
            ("dep::anime::Frieren", &[]),
            ("dep::Pruned", &[3]),
        ]);
        let keep = BTreeSet::from(["dep::Anime::Frieren".to_owned()]);
        let plan = delete_plan(&anki, &keep, &[move_cards(&[1], "dep::Core")], &HashSet::from([3]));
        assert_eq!(deleted(&plan), ["- deck dep::Pruned (empty)"]);
    }

    #[test]
    fn only_the_topmost_empty_deck_is_deleted() {
        let anki = decks(&[("dep::Test", &[1]), ("dep::Test::Pitch", &[1]), ("dep::Core", &[2])]);
        let keep = BTreeSet::from(["dep::Core".to_owned()]);
        let plan = delete_plan(&anki, &keep, &[move_cards(&[1], "dep::Core")], &HashSet::new());
        assert_eq!(deleted(&plan), ["- deck dep::Test (empty)"]);
    }
}
