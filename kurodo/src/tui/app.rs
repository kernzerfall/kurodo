//! TUI state and key handling.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::{ListState, TableState};

use kurodo_core::query::Query;
use kurodo_core::{Kura, Note, NoteRef};

use crate::commands::{default_file, describe_error};

pub enum Mode {
    Browse,
    /// Typing in the filter line.
    Filter,
    ConfirmDelete,
    /// Choosing the deck file to move the selected note to.
    PickFile {
        choices: Vec<usize>,
        list: ListState,
    },
    Help,
}

/// Work that needs the normal terminal (editor, sync output).
pub enum Job {
    Edit(NoteRef),
    Add(usize),
    Sync { dry_run: bool },
}

pub enum Outcome {
    Continue,
    Quit,
    Run(Job),
}

pub struct App {
    pub kura: Kura,
    /// All notes, as of the last reload.
    pub notes: Vec<Note>,
    /// Indices into `notes` that match the filter.
    pub shown: Vec<usize>,
    pub filter: String,
    pub mode: Mode,
    pub table: TableState,
    pub status: String,
    /// Lines the detail pane is scrolled down by.
    pub detail_scroll: u16,
    /// Id to select after the next reload (e.g. a just-added note).
    select_after_reload: Option<String>,
}

impl App {
    pub fn new(kura: Kura) -> Self {
        let mut app = Self {
            kura,
            notes: Vec::new(),
            shown: Vec::new(),
            filter: String::new(),
            mode: Mode::Browse,
            table: TableState::default(),
            status: String::new(),
            detail_scroll: 0,
            select_after_reload: None,
        };
        app.refresh();
        app
    }

    pub fn selected(&self) -> Option<&Note> {
        let row = self.table.selected()?;
        self.shown.get(row).map(|&i| &self.notes[i])
    }

    pub fn select_id_later(&mut self, id: String) {
        self.select_after_reload = Some(id);
    }

    /// Re-reads the kura from disk after a job and shows its result.
    pub fn after_job(&mut self, status: String) {
        self.reload();
        self.status = status;
    }

    fn reload(&mut self) {
        let keep = self.select_after_reload.take().or_else(|| self.selected().and_then(|n| n.id.clone()));
        match self.kura.reload() {
            Ok(()) => self.status = "reloaded".to_owned(),
            Err(err) => self.status = format!("reload failed: {}", describe_error(err)),
        }
        self.refresh();
        if let Some(id) = keep {
            self.select_id(&id);
        }
    }

    /// Rebuilds the note list from the in-memory kura.
    fn refresh(&mut self) {
        self.notes = self.kura.notes();
        self.apply_filter();
    }

    fn apply_filter(&mut self) {
        let keep = self.selected().and_then(|note| note.id.clone());
        let query = Query::parse(&self.filter);
        self.shown = (0..self.notes.len()).filter(|&i| query.matches(&self.notes[i])).collect();
        let row = self.table.selected().unwrap_or(0).min(self.shown.len().saturating_sub(1));
        self.table.select((!self.shown.is_empty()).then_some(row));
        if let Some(id) = keep {
            self.select_id(&id);
        }
    }

    fn select_id(&mut self, id: &str) {
        if let Some(row) = self.shown.iter().position(|&i| self.notes[i].id.as_deref() == Some(id)) {
            self.table.select(Some(row));
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.shown.is_empty() {
            return;
        }
        let last = self.shown.len() - 1;
        let row = self.table.selected().unwrap_or(0).saturating_add_signed(delta).min(last);
        self.table.select(Some(row));
        self.detail_scroll = 0;
    }

    // ------------------------------------------------------------- keys

    pub fn handle_key(&mut self, key: KeyEvent) -> Outcome {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Outcome::Quit;
        }
        match self.mode {
            Mode::Browse => self.browse_key(key),
            Mode::Filter => self.filter_key(key),
            Mode::ConfirmDelete => self.confirm_key(key),
            Mode::PickFile { .. } => self.pick_key(key),
            Mode::Help => {
                self.mode = Mode::Browse;
                Outcome::Continue
            }
        }
    }

    fn browse_key(&mut self, key: KeyEvent) -> Outcome {
        self.status.clear();
        let page = 10;
        match key.code {
            KeyCode::Char('q') => return Outcome::Quit,
            KeyCode::Esc if !self.filter.is_empty() => {
                self.filter.clear();
                self.apply_filter();
            }
            KeyCode::Esc => return Outcome::Quit,
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::PageDown => self.move_selection(page),
            KeyCode::PageUp => self.move_selection(-page),
            KeyCode::Home | KeyCode::Char('g') => self.move_selection(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.move_selection(isize::MAX / 2),
            KeyCode::Char('/') => self.mode = Mode::Filter,
            KeyCode::Char('J') => self.detail_scroll = self.detail_scroll.saturating_add(3),
            KeyCode::Char('K') => self.detail_scroll = self.detail_scroll.saturating_sub(3),
            KeyCode::Char('?') => self.mode = Mode::Help,
            KeyCode::Char('r') => self.reload(),
            KeyCode::Enter | KeyCode::Char('e') => {
                if let Some(note) = self.selected() {
                    return Outcome::Run(Job::Edit(note.at));
                }
            }
            KeyCode::Char('a') => {
                match self.selected().map(|n| n.at.file).or(default_file(&self.kura).ok()) {
                    Some(file) => return Outcome::Run(Job::Add(file)),
                    None => self.status = "no deck file to add to".to_owned(),
                }
            }
            KeyCode::Char('d') if self.selected().is_some() => self.mode = Mode::ConfirmDelete,
            KeyCode::Char('m') => self.start_move(),
            KeyCode::Char('s') => return Outcome::Run(Job::Sync { dry_run: false }),
            KeyCode::Char('S') => return Outcome::Run(Job::Sync { dry_run: true }),
            _ => {}
        }
        Outcome::Continue
    }

    fn filter_key(&mut self, key: KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Enter => self.mode = Mode::Browse,
            KeyCode::Esc => {
                self.filter.clear();
                self.mode = Mode::Browse;
            }
            KeyCode::Backspace => {
                self.filter.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.filter.clear(),
            KeyCode::Char(c) => self.filter.push(c),
            KeyCode::Down => self.move_selection(1),
            KeyCode::Up => self.move_selection(-1),
            _ => return Outcome::Continue,
        }
        self.apply_filter();
        Outcome::Continue
    }

    fn confirm_key(&mut self, key: KeyEvent) -> Outcome {
        self.mode = Mode::Browse;
        if let (KeyCode::Char('y'), Some(note)) = (key.code, self.selected().cloned()) {
            let title = note.title(self.kura.notetype(&note));
            self.kura.remove_note(note.at);
            self.status = match self.kura.save() {
                Ok(_) => format!("removed {title}; Anki keeps it until `sync --prune`"),
                Err(err) => format!("error: {}", describe_error(err)),
            };
            self.refresh();
        }
        Outcome::Continue
    }

    fn start_move(&mut self) {
        let Some(note) = self.selected() else { return };
        let (from, notetype) = (note.at.file, note.notetype.clone());
        let choices: Vec<usize> = (0..self.kura.files.len())
            .filter(|&f| f != from && self.kura.files[f].notetype() == Some(notetype.as_str()))
            .collect();
        match choices.is_empty() {
            true => {
                self.status =
                    format!("no other deck file holds {notetype} notes (create one with `kurodo new-deck`)")
            }
            false => {
                self.mode = Mode::PickFile { choices, list: ListState::default().with_selected(Some(0)) }
            }
        }
    }

    fn pick_key(&mut self, key: KeyEvent) -> Outcome {
        let Mode::PickFile { choices, list } = &mut self.mode else { return Outcome::Continue };
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => list.select_next(),
            KeyCode::Up | KeyCode::Char('k') => list.select_previous(),
            KeyCode::Enter => {
                let target = list.selected().and_then(|i| choices.get(i).copied());
                self.mode = Mode::Browse;
                if let (Some(target), Some(note)) = (target, self.selected().cloned()) {
                    self.status = match self.kura.move_note(note.at, target).and_then(|_| self.kura.save()) {
                        Ok(_) => format!("moved to {}", self.kura.files[target].rel.display()),
                        Err(err) => format!("error: {}", describe_error(err)),
                    };
                    self.refresh();
                }
            }
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Browse,
            _ => {}
        }
        Outcome::Continue
    }
}
