//! Aligned text columns for terminal output, aware of wide (CJK) characters.

use std::io::IsTerminal;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const GAP: &str = "  ";

/// Prints rows as aligned columns. On a terminal, lines are cut to its width.
pub fn print(rows: &[Vec<String>]) {
    let max_width = std::io::stdout()
        .is_terminal()
        .then(|| ratatui::crossterm::terminal::size().ok())
        .flatten()
        .map(|(cols, _)| usize::from(cols));
    for line in layout(rows) {
        match max_width {
            Some(width) => println!("{}", truncate(&line, width)),
            None => println!("{line}"),
        }
    }
}

fn layout(rows: &[Vec<String>]) -> Vec<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|col| rows.iter().filter_map(|row| row.get(col)).map(|cell| cell.width()).max().unwrap_or(0))
        .collect();
    rows.iter()
        .map(|row| {
            let cells = row.iter().enumerate().map(|(col, cell)| match col + 1 == row.len() {
                true => cell.clone(),
                false => format!("{cell}{}", " ".repeat(widths[col] - cell.width())),
            });
            cells.collect::<Vec<_>>().join(GAP).trim_end().to_owned()
        })
        .collect()
}

/// Cuts `text` to at most `width` display columns, ending in `…` if cut.
pub fn truncate(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        used += w;
        out.push(c);
    }
    out + "…"
}

/// Multi-line field text on one line.
pub fn one_line(text: &str) -> String {
    text.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_wide_characters() {
        let rows = vec![vec!["世界".into(), "x".into()], vec!["ab".into(), "y".into()]];
        assert_eq!(layout(&rows), ["世界  x", "ab    y"]);
    }

    #[test]
    fn truncates_by_display_width() {
        assert_eq!(truncate("世界世界", 5), "世界…");
        assert_eq!(truncate("abc", 3), "abc");
    }
}
