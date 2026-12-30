//! CSV files and the tab-separated text spreadsheets exchange through the clipboard.

use super::refs::{MAX_COLS, MAX_ROWS, Pos, Rect};

pub fn write(rows: impl IntoIterator<Item = Vec<String>>, sep: char) -> String {
    let mut out = String::new();
    for (i, row) in rows.into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        for (j, cell) in row.iter().enumerate() {
            if j > 0 {
                out.push(sep);
            }
            if cell.contains([sep, '"', '\n', '\r']) {
                out.push('"');
                out.push_str(&cell.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(cell);
            }
        }
    }
    out
}

/// Streams fields into a temporary sheet. Discard it if the input doesn't fit.
pub fn read(text: &str, sep: char, start: Pos, mut field: impl FnMut(Pos, &str)) -> Option<Rect> {
    if start.col >= MAX_COLS || start.row >= MAX_ROWS {
        return None;
    }
    let mut at = start;
    let mut last_col = at.col;
    let mut cell = String::new();
    let mut chars = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .chars()
        .peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            c if quoted => cell.push(c),
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if chars.peek().is_none() {
                    break;
                }
                field(at, &cell);
                cell.clear();
                at.col = start.col;
                at.row += 1;
                if at.row == MAX_ROWS {
                    return None;
                }
            }
            c if c == sep => {
                field(at, &cell);
                cell.clear();
                at.col += 1;
                if at.col == MAX_COLS {
                    return None;
                }
                last_col = last_col.max(at.col);
            }
            c => cell.push(c),
        }
    }
    field(at, &cell);
    Some(Rect::new(start, Pos::new(last_col, at.row)))
}
