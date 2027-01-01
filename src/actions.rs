//! Commands from keys, menus and the toolbar, and moving around the grid.

use rune::{Key, KeyEvent, PopupItem, PopupMenu, Tx};

use crate::app::{App, Clip, Popover};
use crate::edit::Place;
use crate::engine::refs::{MAX_COLS, MAX_ROWS};
use crate::engine::{
    Cell, Format, HAlign, Pos, Rect, Splice, Style, Tint, Value, col_name, delimited,
};
use crate::grid;
use crate::store::Selection;
#[cfg(not(target_arch = "wasm32"))]
use crate::{store, sync::fnv};

impl App {
    pub fn select(&mut self, active: Pos, far: Pos) {
        self.notice = None;
        self.doc_mut().select(Selection { active, far });
        self.popover = None;
    }

    /// Moves the active cell, or the selection's far corner when extending.
    pub fn go(&mut self, step: (i32, i32), extend: bool, tx: &mut Tx) {
        let sel = self.sel();
        let to = grid::step(
            self.sheet(),
            if extend { sel.far } else { sel.active },
            step,
        );
        self.select(if extend { sel.active } else { to }, to);
        self.tab_from = None;
        grid::reveal(self, to, tx);
    }

    /// Jumps to the end of the run of filled cells, as Command-arrow does.
    fn jump(&mut self, step: (i32, i32), extend: bool, tx: &mut Tx) {
        let sel = self.sel();
        let sheet = self.sheet();
        let filled = |p: Pos| !sheet.input(p).is_empty();
        let mut p = if extend { sel.far } else { sel.active };
        let first = grid::step(sheet, p, step);
        let within = filled(p) && filled(first);
        p = first;
        loop {
            let next = grid::step(sheet, p, step);
            if next == p || (within && !filled(next)) || (!within && filled(p)) {
                break;
            }
            p = next;
        }
        self.select(if extend { sel.active } else { p }, p);
        grid::reveal(self, p, tx);
    }

    /// After Return: down a row, back to where a run of Tabs began.
    pub fn next_row(&mut self, back: bool, tx: &mut Tx) {
        let from = self.tab_from.take();
        if let Some(col) = from.filter(|_| !back) {
            let row = self.sel().active.row;
            self.select(Pos::new(col, row), Pos::new(col, row));
        }
        self.go((0, if back { -1 } else { 1 }), false, tx);
    }

    pub fn next_col(&mut self, back: bool, tx: &mut Tx) {
        let from = self.tab_from.unwrap_or(self.sel().active.col);
        self.go((if back { -1 } else { 1 }, 0), false, tx);
        self.tab_from = Some(from);
    }

    /// Keys no text field took.
    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        self.swipe.close();
        let (shift, cmd) = (ev.mods.shift, ev.mods.cmd);
        if let Key::Command(c) = &ev.key {
            let id = match (c, shift) {
                ('n', false) => "new",
                ('\\', _) => "sidebar",
                _ if tx.text_focused() => return false,
                ('z', false) => "undo",
                ('z', true) | ('y', _) => "redo",
                ('c', _) => "copy",
                ('x', _) => "cut",
                ('b', _) => "bold",
                ('i', _) => "italic",
                ('d', _) => "fill-down",
                ('r', _) => "fill-right",
                ('a', _) => "select-all",
                _ => return false,
            };
            return self.command(id, tx);
        }
        if tx.text_focused() || self.editing.is_some() {
            return false;
        }
        if matches!(ev.key, Key::Escape) {
            self.notice = None;
        }
        if let Some(step) = grid::arrow(&ev.key) {
            if cmd {
                self.jump(step, shift, tx);
            } else {
                self.go(step, shift, tx);
            }
            return true;
        }
        let page = ((self.viewport[3] - grid::HEAD_H) / grid::ROW_H).max(2.0) as i32 - 1;
        match &ev.key {
            Key::Text(t) if !cmd && !ev.mods.ctrl && !t.chars().any(char::is_control) => {
                self.begin_edit(Place::Cell, Some(t), tx);
            }
            Key::Enter | Key::Function(2) => self.begin_edit(Place::Cell, None, tx),
            Key::Tab => self.next_col(shift, tx),
            Key::Backspace | Key::Delete => return self.command("clear", tx),
            Key::PageDown => self.go((0, page), shift, tx),
            Key::PageUp => self.go((0, -page), shift, tx),
            Key::Home => self.go((-(crate::engine::refs::MAX_COLS as i32), 0), shift, tx),
            Key::Escape if self.popover.is_some() => self.popover = None,
            Key::Escape if self.showing_deleted => self.showing_deleted = false,
            Key::Escape => self.clip = None,
            _ => return false,
        }
        true
    }

    /// Runs a named command. Menus, keys and the toolbar all come here.
    pub fn command(&mut self, id: &str, tx: &mut Tx) -> bool {
        self.notice = None;
        self.popover = None;
        // These leave a cell being edited as it is.
        match id {
            "sidebar" => {
                self.sidebar = !self.sidebar;
                return true;
            }
            "deleted" => {
                self.swipe.close();
                self.sidebar = true;
                self.showing_deleted = !self.showing_deleted && !self.deleted.is_empty();
                return true;
            }
            #[cfg(unix)]
            "agents" => {
                // The panel opens from the sidebar.
                self.sidebar = true;
                self.connect.look();
                self.popover = Some(Popover::Agents);
                return true;
            }
            "sum" | "average" | "count" | "min" | "max" if self.editing.is_none() => {
                self.total(id, tx);
                return true;
            }
            _ => self.commit(tx),
        }
        let r = self.sel().rect();
        let rows = |at, count| Splice {
            cols: false,
            at,
            count,
        };
        let cols = |at, count| Splice {
            cols: true,
            at,
            count,
        };
        let (w, h) = (i64::from(r.cols()), i64::from(r.rows()));
        match id {
            "new" => self.new_doc("", Default::default(), tx),
            "undo" | "redo" => self.undo(tx, id == "redo"),
            "copy" | "cut" => self.copy(id == "cut", tx),
            "paste" => tx.request_paste(),
            "clear" => self.change(tx, |s| s.clear(r)),
            "clear-style" => self.change(tx, |s| s.restyle(r, |st| *st = Style::default())),
            "select-all" => {
                let last = Pos::new(self.sheet().cols() - 1, self.sheet().rows() - 1);
                self.select(Pos::new(0, 0), last);
            }
            "bold" => {
                let on = !self.style().bold;
                self.restyle(tx, move |st| st.bold = on);
            }
            "italic" => {
                let on = !self.style().italic;
                self.restyle(tx, move |st| st.italic = on);
            }
            "left" => self.align(HAlign::Left, tx),
            "center" => self.align(HAlign::Center, tx),
            "right" => self.align(HAlign::Right, tx),
            "auto" => self.format(Format::Auto, tx),
            "number" => self.format(Format::Number, tx),
            "currency" => self.format(Format::Currency, tx),
            "percent" => self.format(Format::Percent, tx),
            "date" => self.format(Format::Date, tx),
            "text" => self.format(Format::Text, tx),
            "more-decimals" => self.decimals(1, tx),
            "fewer-decimals" => self.decimals(-1, tx),
            "row-above" => self.splice(rows(r.min.row, h), tx),
            "row-below" => self.splice(rows(r.max.row + 1, h), tx),
            "col-left" => self.splice(cols(r.min.col, w), tx),
            "col-right" => self.splice(cols(r.max.col + 1, w), tx),
            "delete-rows" => {
                self.splice(rows(r.min.row, -h), tx);
                let active = self.sel().active;
                self.select(
                    Pos::new(active.col, r.min.row),
                    Pos::new(active.col, r.min.row),
                );
            }
            "delete-cols" => {
                self.splice(cols(r.min.col, -w), tx);
                let active = self.sel().active;
                self.select(
                    Pos::new(r.min.col, active.row),
                    Pos::new(r.min.col, active.row),
                );
            }
            "sort-up" | "sort-down" => self.sort(self.sel().active.col, id == "sort-down", tx),
            "header" => self.change(tx, |s| s.header = !s.header),
            "fill-down" => self.fill_edge(true, tx),
            "fill-right" => self.fill_edge(false, tx),
            "copy-csv" => tx.copy(self.csv()),
            #[cfg(not(target_arch = "wasm32"))]
            "import" => self.import(tx),
            #[cfg(not(target_arch = "wasm32"))]
            "export" => self.export(tx),
            #[cfg(not(target_arch = "wasm32"))]
            "folder" => self.pick_place(id, tx),
            "duplicate" => {
                let id = self.doc().id.clone();
                self.duplicate_doc(&id, tx);
            }
            "delete" => {
                let id = self.doc().id.clone();
                self.delete_doc(&id, tx);
            }
            _ => match id.split_once(':').map(|(way, col)| (way, col.parse())) {
                Some((way @ ("sort-up" | "sort-down"), Ok(col))) => {
                    self.sort(col, way == "sort-down", tx);
                }
                _ => return false,
            },
        }
        true
    }

    fn splice(&mut self, edit: Splice, tx: &mut Tx) {
        let mut fits = false;
        self.change(tx, |s| fits = s.splice(edit));
        if !fits {
            tx.announce(
                "The insertion won’t fit in the table.",
                rune::LiveRegion::Assertive,
            );
        }
    }

    /// The active cell's style, which the toolbar shows.
    pub fn style(&self) -> Style {
        self.sheet().style(self.sel().active)
    }

    /// The active cell's format, including one a formula took from its inputs.
    pub fn shown_format(&self) -> Format {
        self.calc
            .values()
            .get(&self.sel().active)
            .map_or(self.style().format, |c| c.format)
    }

    pub fn restyle(&mut self, tx: &mut Tx, f: impl Fn(&mut Style)) {
        self.notice = None;
        let r = self.sheet().trim(self.sel().rect());
        // Allow a full column of new styles, but don't accidentally create
        // millions of empty cells when formatting a sparse selection.
        let size = r.cols() * r.rows();
        if size > MAX_ROWS {
            let mut blank = Style::default();
            f(&mut blank);
            if blank != Style::default()
                && self.sheet().cells_in(r).count() < (size - MAX_ROWS) as usize
            {
                let message = "Format at most 100,000 empty cells at a time.";
                self.notice = Some(message);
                tx.announce(message, rune::LiveRegion::Assertive);
                return;
            }
        }
        self.change(tx, |s| s.restyle(r, f));
    }

    fn align(&mut self, a: HAlign, tx: &mut Tx) {
        let next = (self.style().align != Some(a)).then_some(a);
        self.restyle(tx, move |st| st.align = next);
    }

    fn format(&mut self, format: Format, tx: &mut Tx) {
        self.restyle(tx, move |st| {
            st.format = format;
            st.decimals = None;
        });
    }

    pub fn tint(&mut self, fill: bool, tint: Option<Tint>, tx: &mut Tx) {
        self.commit(tx);
        self.restyle(tx, move |st| {
            if fill {
                st.fill = tint
            } else {
                st.color = tint
            }
        });
        self.popover = None;
    }

    fn decimals(&mut self, by: i8, tx: &mut Tx) {
        // Step from what the active cell shows now.
        let shown = self.calc.display(self.sheet(), self.sel().active);
        let places = shown
            .split_once('.')
            .map_or(0, |(_, f)| f.bytes().take_while(u8::is_ascii_digit).count());
        let next = (places as i8 + by).clamp(0, 10) as u8;
        self.restyle(tx, move |st| st.decimals = Some(next));
    }

    /// Sorts the selected rows by one of their columns, or the rows around a single cell.
    fn sort(&mut self, col: u32, descending: bool, tx: &mut Tx) {
        let sel = self.sel();
        let r = self.sheet().trim(sel.rect());
        let region = if r.rows() > 1 && r.cols() > 1 {
            self.sheet().sort_within(r)
        } else {
            self.sheet().sort_region(Pos::new(col, sel.active.row))
        };
        if let Some(region) = region {
            let mut sorted = self.sheet().clone();
            sorted.sort(region, col, descending, self.calc.values());
            self.change(tx, |s| *s = sorted);
        }
    }

    /// Copies the selection's first row or column over the rest of it, or into a single cell from
    /// its neighbour.
    fn fill_edge(&mut self, down: bool, tx: &mut Tx) {
        let r = self.sel().rect();
        let (src, dst) = if down {
            let top = if r.rows() == 1 {
                r.min.row.saturating_sub(1)
            } else {
                r.min.row
            };
            let row = |a, b| Rect::new(Pos::new(r.min.col, a), Pos::new(r.max.col, b));
            (row(top, top), row(top, r.max.row))
        } else {
            let left = if r.cols() == 1 {
                r.min.col.saturating_sub(1)
            } else {
                r.min.col
            };
            let col = |a, b| Rect::new(Pos::new(a, r.min.row), Pos::new(b, r.max.row));
            (col(left, left), col(left, r.max.col))
        };
        self.change(tx, |s| s.fill(src, dst));
    }

    /// Totals the selection beneath it, or starts a total of the numbers above the active cell.
    fn total(&mut self, id: &str, tx: &mut Tx) {
        let name = id.to_uppercase();
        let r = self.sheet().trim(self.sel().rect());
        let numbers = self.calc.summary(r).numbers;
        if !r.is_single() && numbers > 0 {
            let row = r.max.row + 1;
            let cols: Vec<u32> = (r.min.col..=r.max.col)
                .filter(|c| {
                    self.calc
                        .summary(Rect::new(Pos::new(*c, r.min.row), Pos::new(*c, r.max.row)))
                        .numbers
                        > 0
                })
                .collect();
            if row >= crate::engine::refs::MAX_ROWS
                || cols
                    .iter()
                    .any(|&c| !self.sheet().input(Pos::new(c, row)).is_empty())
            {
                tx.announce(
                    "Leave space below the selection for totals.",
                    rune::LiveRegion::Assertive,
                );
                return;
            }
            self.change(tx, |s| {
                for col in &cols {
                    let above = Rect::new(Pos::new(*col, r.min.row), Pos::new(*col, r.max.row));
                    s.enter(Pos::new(*col, row), &format!("={name}({above})"));
                }
            });
            let to = Pos::new(cols[0], row);
            self.select(to, to);
            grid::reveal(self, to, tx);
            return;
        }
        let at = self.sel().active;
        let number = |row: u32| matches!(self.calc.value(Pos::new(at.col, row)), Value::Num(_));
        let mut top = at.row;
        while top > 0 && number(top - 1) {
            top -= 1;
        }
        if top < at.row {
            let above = Rect::new(Pos::new(at.col, top), Pos::new(at.col, at.row - 1));
            self.begin_edit(Place::Cell, Some(&format!("={name}({above})")), tx);
        } else {
            self.begin_edit(Place::Cell, Some(&format!("={name}(")), tx);
        }
    }

    fn copy(&mut self, cut: bool, tx: &mut Tx) {
        let rect = self.sheet().trim(self.sel().rect());
        let rows = (rect.min.row..=rect.max.row).map(|r| {
            (rect.min.col..=rect.max.col)
                .map(|c| self.calc.display(self.sheet(), Pos::new(c, r)))
                .collect()
        });
        let text = delimited::write(rows, '\t');
        let cells = self
            .sheet()
            .cells_in(rect)
            .map(|(p, cell)| (p, cell.clone()))
            .collect();
        tx.copy(text.clone());
        self.clip = Some(Clip {
            text,
            doc: self.doc().id.clone(),
            rect,
            cells,
            cut,
        });
    }

    pub fn paste(&mut self, text: &str, tx: &mut Tx) {
        self.commit(tx);
        let at = self.sel().rect();
        // Line endings may come back changed from the system clipboard.
        let same = |a: &str, b: &str| {
            a == b || a.replace("\r\n", "\n").trim_end_matches('\n') == b.trim_end_matches('\n')
        };
        let clip = self.clip.take().filter(|c| same(text, &c.text));
        let landed = if let Some(c) = clip {
            let (w, h) = (c.rect.cols(), c.rect.rows());
            // A copy repeats to fill a selection that is a multiple of its size.
            let dst = self.sheet().trim(at);
            let tiles = !c.cut && dst.cols().is_multiple_of(w) && dst.rows().is_multiple_of(h);
            let max = if tiles {
                dst.max
            } else {
                Pos::new(at.min.col + w - 1, at.min.row + h - 1)
            };
            if max.col >= MAX_COLS || max.row >= MAX_ROWS {
                self.clip = Some(c);
                tx.announce(
                    "The paste won’t fit in the table.",
                    rune::LiveRegion::Assertive,
                );
                return;
            }
            let dst = Rect::new(at.min, max);
            let cut = c.cut && c.doc == self.doc().id;
            if cut
                && !self
                    .sheet()
                    .cells_in(c.rect)
                    .eq(c.cells.iter().map(|(p, v)| (*p, v)))
            {
                self.clip = Some(c);
                tx.announce(
                    "The cut cells have changed. Cut them again.",
                    rune::LiveRegion::Assertive,
                );
                return;
            }
            self.change(tx, |s| {
                if cut {
                    for (p, _) in &c.cells {
                        s.put(*p, Cell::default());
                    }
                }
                // Holes clear their destinations, even when a cut overlaps its source.
                if c.cells.len() < (w * h) as usize {
                    for p in s.filled(dst) {
                        s.put(p, Cell::default());
                    }
                }
                for row in (dst.min.row..=dst.max.row).step_by(h as usize) {
                    for col in (dst.min.col..=dst.max.col).step_by(w as usize) {
                        let dc = i64::from(col) - i64::from(c.rect.min.col);
                        let dr = i64::from(row) - i64::from(c.rect.min.row);
                        for (p, cell) in &c.cells {
                            let mut cell = cell.clone();
                            if cell.is_formula() && !cut {
                                cell.input =
                                    crate::engine::parse::shift_input(&cell.input, dc, dr).into();
                            }
                            let to = Pos::new(
                                col + p.col - c.rect.min.col,
                                row + p.row - c.rect.min.row,
                            );
                            s.put(to, cell);
                        }
                    }
                }
                s.include(dst.max);
            });
            // A copy pastes again and again. A cut moves its cells once.
            if !c.cut {
                self.clip = Some(c);
            }
            dst
        } else {
            let mut sheet = self.sheet().clone();
            let mut first = String::new();
            let Some(mut dst) = delimited::read(text, '\t', at.min, |p, input| {
                if p == at.min {
                    first.push_str(input);
                }
                if !input.is_empty() || sheet.cell(p).is_some() {
                    sheet.enter(p, input);
                }
            }) else {
                tx.announce(
                    "The paste won’t fit in the table.",
                    rune::LiveRegion::Assertive,
                );
                return;
            };
            // One copied value fills the whole selection.
            if dst.is_single() && !at.is_single() {
                dst = self.sheet().trim(at);
                if first.is_empty() {
                    sheet.clear(dst);
                } else {
                    dst.iter().skip(1).for_each(|p| sheet.enter(p, &first));
                }
            }
            sheet.include(dst.max);
            self.change(tx, |s| *s = sheet);
            dst
        };
        self.select(landed.min, landed.max);
    }

    /// The table as shown, for other spreadsheets.
    fn csv(&self) -> String {
        let (cols, rows) = self.sheet().used();
        let row = |r| {
            (0..cols)
                .map(|c| self.calc.display(self.sheet(), Pos::new(c, r)))
                .collect()
        };
        delimited::write((0..rows).map(row), ',')
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn import(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Import CSV".into(),
            filters: vec![(
                "Tables".into(),
                vec!["csv".into(), "tsv".into(), "txt".into()],
            )],
            ..Default::default()
        };
        tx.open_file(options, |s: &mut Self, picked, tx| {
            if let Ok(Some(path)) = picked {
                s.import_file(&path, tx);
            }
        });
    }

    /// Shows the table already made from a file, or makes one if there is none or the file has
    /// changed since.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_file(&mut self, path: &std::path::Path, tx: &mut Tx) {
        self.read_table(path, true, tx);
    }

    /// Makes a new table from a CSV or tab-separated file.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn import_file(&mut self, path: &std::path::Path, tx: &mut Tx) {
        self.read_table(path, false, tx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn read_table(&mut self, path: &std::path::Path, reopen: bool, tx: &mut Tx) {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) => {
                tx.announce(format!("Couldn’t import: {e}"), rune::LiveRegion::Assertive);
                return;
            }
        };
        // Match and import the same snapshot, even if the file changes while Finder opens it.
        let hash = fnv(&bytes);
        let source = path.to_string_lossy();
        let parse = || {
            let text = std::str::from_utf8(&bytes).map_err(|_| "The file isn’t valid UTF-8.")?;
            let sep = if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
            {
                ','
            } else {
                '\t'
            };
            let mut sheet = crate::engine::Sheet::default();
            delimited::read(text, sep, Pos::new(0, 0), |p, input| {
                if !input.is_empty() {
                    sheet.enter(p, input);
                }
            })
            .ok_or("The file won’t fit in a table.")?;
            sheet.header = true;
            Ok::<_, &'static str>(sheet)
        };

        // Normally a known file needs no parsing. During startup recovery, try the
        // library after parsing, before choosing a table or reporting an import error.
        let prepared = (reopen && self.opening).then(parse);
        let settled = matches!(prepared, Some(Ok(_)));
        if settled {
            self.settle(tx);
        } else if prepared.is_some() {
            // An older import can still match even if a new import would be rejected.
            self.save();
        }
        if reopen
            && let Some((id, previous)) = self
                .pending_imports
                .get(source.as_ref())
                .map(|(id, hash, _)| (id.clone(), *hash))
                .or_else(|| store::load_imports(&self.prefs).remove(source.as_ref()))
            && hash == previous
            && self.docs.iter().any(|d| d.id == id)
        {
            self.search.clear();
            self.showing_deleted = false;
            if settled {
                self.show_selected_doc(&id, tx);
            } else {
                self.select_doc(&id, tx);
            }
            return;
        }
        let sheet = match prepared.unwrap_or_else(parse) {
            Ok(sheet) => sheet,
            Err(message) => {
                tx.announce(message, rune::LiveRegion::Assertive);
                return;
            }
        };
        let title = path
            .file_stem()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if !settled {
            self.settle(tx);
        }
        self.show_new_doc(&title, sheet, tx);
        let made = (self.doc().id.clone(), hash, reopen);
        self.pending_imports.insert(source.into_owned(), made);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn export(&mut self, tx: &mut Tx) {
        let name = if self.doc().title.is_empty() {
            "Untitled"
        } else {
            &self.doc().title
        };
        let options = rune::FileDialogOptions {
            title: "Export CSV".into(),
            file_name: Some(format!("{}.csv", name.replace(['/', ':'], "-"))),
            ..Default::default()
        };
        let csv = self.csv();
        tx.save_file(options, move |_: &mut Self, picked, tx| {
            if let Ok(Some(path)) = picked
                && let Err(e) = crate::files::replace(&path, &csv, 0o666)
            {
                tx.announce(format!("Couldn’t export: {e}"), rune::LiveRegion::Assertive);
            }
        });
    }
}

/// Adds `(id, title)` pairs to a menu, with a separator at each empty id.
fn add(menu: PopupMenu, items: &[(&str, &str)]) -> PopupMenu {
    items.iter().fold(menu, |m, (id, title)| {
        if id.is_empty() {
            m.separator()
        } else {
            m.item(PopupItem::new(*id, *title))
        }
    })
}

/// Adds the sort commands, which ask for the column when several are selected.
fn add_sorts(menu: PopupMenu, app: &App) -> PopupMenu {
    let sheet = app.sheet();
    let r = sheet.trim(app.sel().rect());
    let ways = [
        ("sort-up", "Sort Ascending"),
        ("sort-down", "Sort Descending"),
    ];
    if r.cols() == 1 {
        return add(menu, &ways);
    }
    ways.into_iter().fold(menu, |m, (id, title)| {
        let columns = (r.min.col..=r.max.col).map(|c| {
            let heading = Pos::new(c, 0);
            let mut name = format!("Column {}", col_name(c));
            if sheet.header && !sheet.input(heading).is_empty() {
                name = format!("{name} ({})", app.calc.display(sheet, heading));
            }
            PopupItem::new(format!("{id}:{c}"), name)
        });
        m.submenu(format!("{title} By"), PopupMenu::new().items(columns))
    })
}

pub fn cell_menu(app: &App) -> PopupMenu {
    let r = app.sel().rect();
    let rows = if r.rows() == 1 {
        "Delete Row".into()
    } else {
        format!("Delete {} Rows", r.rows())
    };
    let cols = if r.cols() == 1 {
        "Delete Column".into()
    } else {
        format!("Delete {} Columns", r.cols())
    };
    let m = add(
        PopupMenu::new(),
        &[
            ("cut", "Cut"),
            ("copy", "Copy"),
            ("paste", "Paste"),
            ("", ""),
            ("row-above", "Insert Row Above"),
            ("row-below", "Insert Row Below"),
            ("col-left", "Insert Column Before"),
            ("col-right", "Insert Column After"),
            ("", ""),
        ],
    );
    add(
        add_sorts(m, app),
        &[
            ("", ""),
            ("clear", "Clear Contents"),
            ("clear-style", "Clear Formatting"),
            ("delete-rows", &rows),
            ("delete-cols", &cols),
        ],
    )
}

pub fn format_menu(app: &App) -> PopupMenu {
    let now = app.shown_format();
    let item = |id: &str, title: &str, f: Format| PopupItem::new(id, title).checked(now == f);
    PopupMenu::new()
        .item(item("auto", "Automatic", Format::Auto))
        .item(item("number", "Number", Format::Number))
        .item(item("currency", "Currency", Format::Currency))
        .item(item("percent", "Percent", Format::Percent))
        .item(item("date", "Date", Format::Date))
        .item(item("text", "Plain Text", Format::Text))
        .separator()
        .item(PopupItem::new("more-decimals", "More Decimals"))
        .item(PopupItem::new("fewer-decimals", "Fewer Decimals"))
}

pub fn total_menu() -> PopupMenu {
    add(
        PopupMenu::new(),
        &[
            ("sum", "Sum"),
            ("average", "Average"),
            ("count", "Count"),
            ("min", "Minimum"),
            ("max", "Maximum"),
        ],
    )
}

pub fn more_menu(app: &App) -> PopupMenu {
    let m = PopupMenu::new()
        .item(PopupItem::new("header", "Keep First Row in View").checked(app.sheet().header))
        .separator();
    let m = add_sorts(m, app).separator();
    #[cfg(not(target_arch = "wasm32"))]
    let m = m
        .item(PopupItem::new("import", "Import CSV…"))
        .item(PopupItem::new("export", "Export CSV…"));
    m.item(PopupItem::new("copy-csv", "Copy Table as CSV"))
        .separator()
        .item(PopupItem::new("duplicate", "Duplicate Table"))
        .item(PopupItem::new("delete", "Delete Table").destructive(true))
}
