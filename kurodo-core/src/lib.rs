//! kurodo-core: the kura model behind kurodo, usable from any frontend
//! (the `kurodo` CLI and TUI, an mpv mining script, …).
//!
//! A *kura* is a directory of plain KDL files: notes, note types and
//! styling. This crate reads, validates and edits one, renders its fields
//! to the HTML Anki stores, and syncs it into a running Anki through the
//! AnkiConnect add-on.
//!
//! It never prints and never decides for the user: finding a kura (e.g.
//! walking up from the current directory), asking questions and showing
//! results are the frontend's job. Errors are typed ([`Error`]); debug
//! output goes through the [`log`] crate.
//!
//! ```no_run
//! use kurodo_core::{Kura, query::Query};
//!
//! let mut kura = Kura::open("/home/me/my-kura".as_ref())?;
//! let hits = kura.notes().into_iter().filter(|n| Query::parse("Word:触").matches(n)).count();
//! let report = kurodo_core::sync::run(&mut kura, Default::default())?;
//! println!("{hits} notes; {}", report.plan.summary());
//! # Ok::<(), kurodo_core::Error>(())
//! ```
//!
//! Module map:
//!
//! - [`kura`]: reading, validating and editing the files on disk
//! - [`markup`]: the `[base|ruby]` / `<<…>>` mini-language inside fields
//! - [`pitch`]: L/H pitch patterns drawn as a graph over a reading
//! - [`query`]: the search language for filtering notes
//! - [`anki`]: a thin, typed AnkiConnect client
//! - [`sync`]: compare the kura and Anki, plan the changes, apply them
//! - `apkg` (feature `apkg`): Anki packages for publishing a kura
//! - [`error`]: the error types

pub mod anki;
#[cfg(feature = "apkg")]
pub mod apkg;
pub mod error;
mod kdl_ext;
pub mod kura;
pub mod markup;
pub mod pitch;
pub mod query;
pub mod sync;

pub use error::{Error, Result};
/// The `kdl` crate, for the [`kdl::KdlNode`]s some APIs take and return.
pub use kdl;
pub use kura::{Issue, Kura, Note, NoteRef, NoteType};
