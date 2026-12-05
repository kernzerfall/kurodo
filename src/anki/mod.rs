//! A small, typed client for the AnkiConnect add-on
//! (<https://foosoft.net/projects/anki-connect/>).
//!
//! `client.rs` is the transport (one JSON request per action, plus batched
//! `multi`); `api.rs` names the actions kurodo uses and their result types.

mod api;
mod client;

pub use api::TemplateSides;
pub use client::{Action, AnkiConnect};
