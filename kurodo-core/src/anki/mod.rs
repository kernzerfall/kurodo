//! A small, typed client for the AnkiConnect add-on
//! (<https://foosoft.net/projects/anki-connect/>).
//!
//! `client.rs` is the transport (one JSON request per action, plus batched
//! `multi`); `api.rs` names the actions kurodo uses and their result types.

mod api;
mod client;

pub use api::{CardInfo, FieldValue, NoteInfo, TemplateSides, search_quote, template_json};
pub use client::{Action, AnkiConnect, AnkiError, Result};
