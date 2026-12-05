//! Note ids: 10 random hex digits, stored as `note id="…"` and in Anki's
//! hidden `ID` field. They are how a note is found again in Anki, so every
//! other field can change freely.

use std::collections::HashSet;

use kdl::KdlNode;

use crate::kdl_ext;

pub fn fresh_id(taken: &mut HashSet<String>) -> String {
    loop {
        let mut bytes = [0u8; 5];
        getrandom::getrandom(&mut bytes).expect("system random number generator");
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        if taken.insert(id.clone()) {
            return id;
        }
    }
}

/// Sets `id="…"` as the note node's first entry.
pub fn set_id(note: &mut KdlNode, id: &str) {
    note.entries_mut().retain(|entry| entry.name().is_none_or(|key| key.value() != "id"));
    note.entries_mut().insert(0, kdl_ext::string_prop_entry("id", id));
}
