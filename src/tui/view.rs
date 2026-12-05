//! Drawing the TUI. Reads [`App`] state; changes nothing but scroll state.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Cell, Clear, List, ListItem, Paragraph, Row, Table, Wrap};

use super::app::{App, Mode};
use crate::columns::one_line;
use crate::markup;

const KEYS: &str = "/ filter  e edit  a add  d delete  m move  s sync  S dry-run  r reload  ? help  q quit";

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [top, main, bottom] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0), Constraint::Length(1)])
            .areas(frame.area());
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(main);

    draw_filter(frame, top, app);
    draw_list(frame, left, app);
    draw_detail(frame, right, app);
    draw_status(frame, bottom, app);

    match &mut app.mode {
        Mode::ConfirmDelete => draw_confirm(frame, app.selected().map(|n| n.location()).unwrap_or_default()),
        Mode::PickFile { choices, list } => {
            let names: Vec<String> =
                choices.iter().map(|&f| app.kura.files[f].rel.display().to_string()).collect();
            let area = centered(frame.area(), 60, names.len() as u16 + 2);
            let items: Vec<ListItem> = names.into_iter().map(ListItem::new).collect();
            let widget = List::new(items)
                .block(Block::bordered().title(" Move to (Enter, Esc cancels) "))
                .highlight_style(Style::new().reversed());
            frame.render_widget(Clear, area);
            frame.render_stateful_widget(widget, area, list);
        }
        Mode::Help => draw_help(frame),
        Mode::Browse | Mode::Filter => {}
    }
}

fn draw_filter(frame: &mut Frame, area: Rect, app: &App) {
    let editing = matches!(app.mode, Mode::Filter);
    let count = format!("  {}/{}", app.shown.len(), app.notes.len());
    let line = Line::from(vec![
        Span::styled(" / ", Style::new().bold()),
        Span::raw(&app.filter),
        Span::styled(count, Style::new().dim()),
    ]);
    frame.render_widget(Paragraph::new(line), area);
    if editing {
        let x = area.x + 3 + unicode_width::UnicodeWidthStr::width(app.filter.as_str()) as u16;
        frame.set_cursor_position((x.min(area.right().saturating_sub(1)), area.y));
    }
}

fn draw_list(frame: &mut Frame, area: Rect, app: &mut App) {
    let rows: Vec<Row> = app
        .shown
        .iter()
        .map(|&i| {
            let note = &app.notes[i];
            let id = note.id.clone().unwrap_or_else(|| "(new)".into());
            let summary = note.summary(app.kura.notetype(note)).into_iter().map(|s| Cell::from(one_line(&s)));
            Row::new([Cell::from(Span::styled(id, Style::new().dim()))].into_iter().chain(summary))
        })
        .collect();
    // Note types may show different numbers of summary fields; size for the widest.
    let columns =
        app.shown.iter().map(|&i| app.kura.notetype(&app.notes[i]).summary.len()).max().unwrap_or(0);
    let widths: Vec<Constraint> = [Constraint::Length(10)]
        .into_iter()
        .chain((1..columns).map(|_| Constraint::Max(14)))
        .chain((columns > 0).then_some(Constraint::Fill(1)))
        .collect();
    let table = Table::new(rows, widths)
        .block(Block::bordered().title(" Notes "))
        .row_highlight_style(Style::new().reversed());
    frame.render_stateful_widget(table, area, &mut app.table);
}

fn draw_detail(frame: &mut Frame, area: Rect, app: &App) {
    let Some(note) = app.selected() else {
        frame.render_widget(Paragraph::new("No notes match.").block(Block::bordered()), area);
        return;
    };
    let nt = app.kura.notetype(note);
    let label = |s: &str| Span::styled(format!("{s} "), Style::new().dim());
    let mut lines = vec![
        Line::from(Span::styled(note.title(nt), Style::new().bold())),
        Line::from(vec![label("id"), Span::raw(note.id.clone().unwrap_or_else(|| "(new)".into()))]),
        Line::from(vec![label("type"), Span::raw(note.notetype.clone())]),
        Line::from(vec![label("file"), Span::raw(note.location())]),
        Line::from(vec![label("deck"), Span::raw(note.anki_deck.clone())]),
        Line::from(vec![label("tags"), Span::raw(note.tags.join(" "))]),
    ];
    for (name, value) in note.fields.iter().filter(|(_, v)| !v.trim().is_empty()) {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(name.clone(), Style::new().add_modifier(Modifier::BOLD).cyan())));
        let shown = match nt.field(name).is_some_and(|f| f.markup) {
            true => markup::to_plain(value),
            false => value.clone(),
        };
        lines.extend(shown.trim_matches('\n').lines().map(|l| Line::from(format!("  {l}"))));
    }
    let widget = Paragraph::new(Text::from(lines))
        .block(Block::bordered())
        .wrap(Wrap { trim: false })
        .scroll((app.detail_scroll, 0));
    frame.render_widget(widget, area);
}

fn draw_status(frame: &mut Frame, area: Rect, app: &App) {
    let text = match (&app.mode, app.status.is_empty()) {
        (Mode::Filter, _) => {
            "type to filter · Enter keep · Esc clear · ? syntax: see `kurodo help list`".to_owned()
        }
        (_, false) => app.status.clone(),
        (_, true) => KEYS.to_owned(),
    };
    frame.render_widget(Paragraph::new(text).dim(), area);
}

fn draw_confirm(frame: &mut Frame, what: String) {
    let area = centered(frame.area(), 60, 3);
    let text = format!("Delete {what} from its deck file? (y/N)");
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(text).block(Block::bordered().title(" Delete ")), area);
}

fn draw_help(frame: &mut Frame) {
    let text = format!(
        "{}\n\nKeys\n  j/k ↑/↓ PgUp/PgDn g/G  move    J/K  scroll the note\n  {KEYS}\n\nAny key closes this help.",
        crate::query::HELP
    );
    let area = centered(frame.area(), 80, 22);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(text).block(Block::bordered().title(" Help ")), area);
}

/// A `width`×`height` rectangle in the middle of `area`.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(area.x + (area.width - width) / 2, area.y + (area.height - height) / 2, width, height)
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;
    use crate::kura::Kura;

    fn screen(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        // Wide characters occupy two cells; the second one is blank.
        buffer
            .content()
            .chunks(120)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>() + "\n")
            .collect()
    }

    fn press(app: &mut App, code: KeyCode) {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    #[test]
    fn filters_and_shows_details() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/kura");
        let mut app = App::new(Kura::open(&root).unwrap());
        press(&mut app, KeyCode::Char('/'));
        for c in "Word:触".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter);
        let shown = screen(&mut app);
        assert!(shown.contains("2/6"), "{shown}");
        assert!(shown.contains("1721bd3da9"), "{shown}");
        assert!(shown.contains("Example"), "{shown}");
        assert!(!shown.contains("End of notes"), "long note should not fit: {shown}");

        for _ in 0..4 {
            press(&mut app, KeyCode::Char('J'));
        }
        assert!(screen(&mut app).contains("End of notes"), "scrolled");

        press(&mut app, KeyCode::Char('?'));
        assert!(screen(&mut app).contains("Query syntax"));
    }
}
