//! What the window shows, and the table-level things a person does: open, make, rename, undo.

use std::cell::Cell as StdCell;
use std::rc::Rc;

use rune::prefs::Prefs;
use rune::time::{SystemTime, UNIX_EPOCH};
use rune::{LocalTime, PopupMenuRequest, TextEdit, Tx};

use crate::edit::Editing;
use crate::engine::{Calc, Cell, Pos, Rect, Sheet, date, sheet::Snapshot};
use crate::grid::{self, Band};
use crate::samples;
use crate::store::{self, Deleted, Doc, Selection};
use crate::swipe::Swipe;

#[cfg(target_arch = "wasm32")]
pub(crate) mod browser;

pub const APP_ID: &str = "app.tables";
/// Seconds of quiet after an edit before it's written.
const SAVE_AFTER: f64 = 0.4;
/// Keep a storage outage from causing a write on every frame.
const RETRY_AFTER: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Popover {
    TextColor,
    Fill,
    /// The apps whose agents can work in the tables.
    #[cfg(unix)]
    Agents,
}

/// Cells on the clipboard, kept so a paste inside the app carries formulas and styles.
pub struct Clip {
    /// The text also given to the system clipboard. Another app's copy replaces it there, and
    /// then this no longer applies.
    pub text: String,
    pub doc: String,
    pub rect: Rect,
    pub cells: Vec<(Pos, Cell)>,
    pub cut: bool,
}

/// What a held pointer is doing in the grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hold {
    Select,
    Columns,
    Rows,
    /// Writing a reference into the formula being edited.
    Point(Pos),
    Fill(Rect),
    Resize {
        col: u32,
        from: f32,
    },
}

pub struct App {
    pub docs: Vec<Doc>,
    /// Index into `docs` of the table on screen.
    pub open: usize,
    pub calc: Calc,
    pub editing: Option<Editing>,
    /// The text being edited in a cell or the formula bar.
    pub input: TextEdit,
    pub title: TextEdit,
    pub search: TextEdit,
    pub sidebar: bool,
    pub popover: Option<Popover>,
    pub notice: Option<&'static str>,
    /// A context menu on platforms without native ones.
    pub menu: Option<PopupMenuRequest>,
    pub swipe: Swipe,
    /// Deleted tables, newest first.
    pub deleted: Vec<Deleted>,
    /// The list shows the deleted tables instead.
    pub showing_deleted: bool,
    /// Tables deleted since the last edit, which Undo brings back, last one first.
    undeletes: Vec<String>,
    pub clip: Option<Clip>,
    pub hold: Option<Hold>,
    /// Return goes back to the column a run of Tabs began in.
    pub tab_from: Option<u32>,
    /// The grid's scroll offset, updated as it scrolls without redrawing the view.
    pub scroll: Rc<StdCell<[f32; 2]>>,
    /// The grid viewport's rect in the window.
    pub viewport: [f32; 4],
    /// The rows and columns currently drawn.
    pub band: Band,
    pub prefs: Prefs,
    #[cfg(not(target_arch = "wasm32"))]
    pub link: crate::sync::Link,
    /// File path to table id, content hash and whether Finder opened it, until saved.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) pending_imports: std::collections::BTreeMap<String, (String, u64, bool)>,
    #[cfg(unix)]
    pub connect: crate::connect::Connect,
    #[cfg(unix)]
    pub updates: crate::update::Updates,
    /// When unsaved edits are due to be written, on the window's clock.
    save_at: Option<f64>,
    /// The ids of the tables those edits are in.
    unsaved: Vec<String>,
    /// A deletion must reach the recovery list before it leaves the live list.
    trash_pending: bool,
    #[cfg(target_arch = "wasm32")]
    browser: browser::State,
    pub save_failed: bool,
    /// Storage was unavailable at launch. Do not seed or replace a library.
    pub(crate) opening: bool,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The local date and time as a spreadsheet serial.
pub fn now_serial() -> f64 {
    let ms = now_ms();
    let offset = i64::from(LocalTime::at(ms).offset) * 1000;
    (ms + offset) as f64 / 86_400_000.0 + date::UNIX_EPOCH
}

impl App {
    pub fn launch() -> Self {
        Self::with(Prefs::open(APP_ID))
    }

    pub fn with(mut prefs: Prefs) -> Self {
        let opening = !store::ready(&mut prefs);
        let saved = store::load(&prefs);
        let deleted = if opening {
            Vec::new()
        } else {
            store::load_deleted(&mut prefs, now_ms())
        };
        let fresh = !opening && saved.is_none();
        let mut docs = if fresh {
            samples::all(now_ms())
        } else {
            saved.unwrap_or_default()
        };
        if docs.is_empty() {
            let now = now_ms();
            let id = if opening {
                format!("offline-{now}")
            } else {
                "first".into()
            };
            docs.push(Doc::new(id, String::new(), now, Sheet::default()));
        }
        docs.sort_by_key(|d| std::cmp::Reverse(d.modified));
        let mut app = Self {
            docs,
            open: 0,
            calc: Calc::default(),
            editing: None,
            input: TextEdit::new(""),
            title: TextEdit::new(""),
            search: TextEdit::new(""),
            sidebar: true,
            popover: None,
            notice: None,
            menu: None,
            swipe: Swipe::default(),
            deleted,
            showing_deleted: false,
            undeletes: Vec::new(),
            clip: None,
            hold: None,
            tab_from: None,
            scroll: Rc::default(),
            viewport: [0.0, 0.0, 900.0, 700.0],
            band: Band::default(),
            #[cfg(target_arch = "wasm32")]
            browser: browser::State {
                indexes: store::indexes(&prefs),
                replay: !browser::drafts().is_empty(),
                ..Default::default()
            },
            prefs,
            #[cfg(not(target_arch = "wasm32"))]
            link: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            pending_imports: Default::default(),
            #[cfg(unix)]
            connect: Default::default(),
            #[cfg(unix)]
            updates: Default::default(),
            save_at: None,
            unsaved: Vec::new(),
            trash_pending: false,
            save_failed: opening,
            opening,
        };
        #[cfg(target_arch = "wasm32")]
        if !opening && app.browser.indexes.1 != store::deleted_list(&app.deleted) {
            app.queue(browser::Write::Prune);
        }
        #[cfg(target_arch = "wasm32")]
        if fresh || app.browser.replay {
            app.queue(browser::Write::Save);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if fresh {
            app.unsaved = app.docs.iter().map(|d| d.id.clone()).collect();
            app.save();
        }
        #[cfg(not(target_arch = "wasm32"))]
        app.load_link();
        app.show(0);
        app
    }

    pub fn doc(&self) -> &Doc {
        &self.docs[self.open]
    }

    pub fn doc_mut(&mut self) -> &mut Doc {
        &mut self.docs[self.open]
    }

    pub fn sheet(&self) -> &Sheet {
        &self.doc().sheet
    }

    pub fn sel(&self) -> Selection {
        self.doc().sel
    }

    fn show(&mut self, i: usize) {
        self.open = i;
        self.notice = None;
        self.title = TextEdit::new(self.doc().title.clone());
        self.editing = None;
        self.popover = None;
        self.hold = None;
        self.tab_from = None;
        self.scroll.set([0.0, 0.0]);
        self.recalc();
        self.band = grid::band(self);
    }

    pub fn recalc(&mut self) {
        self.doc_mut().preview.take();
        let sheet = self.doc().sheet.clone();
        self.calc.run(&sheet, now_serial());
    }

    /// Runs one undoable change to the open table.
    pub fn change(&mut self, tx: &mut Tx, f: impl FnOnce(&mut Sheet)) {
        self.change_at(self.open, tx, f);
    }

    /// Runs one undoable change to the table at `i`, which then heads the list.
    pub fn change_at(&mut self, i: usize, tx: &mut Tx, f: impl FnOnce(&mut Sheet)) {
        self.update_at(i, None, tx, f);
    }

    /// A rename and edits made together are one undo step.
    pub fn update_at(
        &mut self,
        i: usize,
        title: Option<&str>,
        tx: &mut Tx,
        f: impl FnOnce(&mut Sheet),
    ) {
        let doc = &mut self.docs[i];
        let before = doc.sheet.clone();
        let title = title.filter(|t| *t != doc.title);
        f(&mut doc.sheet);
        if title.is_none() && doc.sheet == before {
            // Even a no-op paste may have allocated fresh input strings.
            doc.sheet = before;
            return;
        }
        if let Some(title) = title.filter(|_| i == self.open) {
            self.title = TextEdit::new(title);
        }
        let old = title.map(|t| std::mem::replace(&mut doc.title, t.into()));
        let recalc = i == self.open && !doc.sheet.same_inputs(&before);
        doc.remember(Snapshot::Whole(before), old);
        if recalc {
            self.recalc();
        }
        self.touched_at(i, tx);
    }

    fn touched(&mut self, tx: &mut Tx) {
        self.touched_at(self.open, tx);
    }

    /// Marks a table edited now, which moves it to the top of the list.
    pub fn touched_at(&mut self, i: usize, tx: &mut Tx) {
        self.undeletes.clear();
        let mut doc = self.docs.remove(i);
        doc.preview.take();
        doc.modified = now_ms();
        if !self.unsaved.contains(&doc.id) {
            self.unsaved.push(doc.id.clone());
        }
        self.docs.insert(0, doc);
        if i == self.open {
            self.open = 0;
            self.band = grid::band(self);
        } else if i > self.open {
            self.open += 1;
        }
        let due = tx.clock() + SAVE_AFTER;
        self.save_at = Some(due);
        tx.wake_at(due);
        #[cfg(target_arch = "wasm32")]
        tx.set_confirm_leave(true);
    }

    pub fn undo(&mut self, tx: &mut Tx, redo: bool) {
        if !redo && let Some(id) = self.undeletes.last().cloned() {
            self.showing_deleted = false;
            self.restore(&id, tx);
            return;
        }
        let doc = self.doc_mut();
        let (from, to) = if redo {
            (&mut doc.redo, &mut doc.undo)
        } else {
            (&mut doc.undo, &mut doc.redo)
        };
        let Some(mut revision) = from.pop() else {
            return;
        };
        let recalc = revision.snapshot.swap(&mut doc.sheet);
        std::mem::swap(&mut doc.sel, &mut revision.sel);
        let renamed = revision.title.is_some();
        if let Some(title) = &mut revision.title {
            std::mem::swap(&mut doc.title, title);
        }
        to.push(revision);
        if renamed {
            self.title = TextEdit::new(doc.title.clone());
        }
        if recalc {
            self.recalc();
        }
        self.touched(tx);
        grid::reveal(self, self.sel().active, tx);
    }

    /// Writes unsaved edits once they are due. Runs every frame.
    pub fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let failed = self.save_failed;
        if self.save_at.is_some_and(|due| clock >= due) {
            self.save();
        }
        #[cfg(target_arch = "wasm32")]
        tx.set_confirm_leave(self.save_failed || !self.unsaved.is_empty() || self.pending_input());
        if self.save_failed && self.save_at.is_none() {
            self.save_at = Some(clock + RETRY_AFTER);
        }
        if let Some(due) = self.save_at {
            tx.wake_at(due);
        }
        self.poll_swipe(clock, tx) || failed != self.save_failed
    }

    pub fn save(&mut self) {
        if self.unsaved.is_empty() && !self.save_failed {
            return;
        }
        self.save_at = None;
        #[cfg(target_arch = "wasm32")]
        if !self.browser.writing {
            self.queue(browser::Write::Save);
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.opening {
            if !store::ready(&mut self.prefs) {
                return;
            }
            self.opening = false;
            self.deleted = store::read_deleted(&mut self.prefs, now_ms(), true);
            let mut saved = store::load(&self.prefs).unwrap_or_default();
            #[cfg(not(target_arch = "wasm32"))]
            if !self.pending_imports.is_empty() {
                // Keep offline edits, but let Finder return to the original live table.
                let imports = store::load_imports(&self.prefs);
                self.pending_imports.retain(|path, (_, hash, reopen)| {
                    !*reopen
                        || !imports.get(path).is_some_and(|(id, old)| {
                            *old == *hash && saved.iter().any(|d| &d.id == id)
                        })
                });
            }
            saved.sort_by_key(|d| std::cmp::Reverse(d.modified));
            if !saved.is_empty()
                && self.unsaved.is_empty()
                && self.editing.is_none()
                && self.title.text.trim() == self.doc().title
            {
                self.docs = saved;
                self.show(0);
            } else {
                self.unsaved = self.docs.iter().map(|d| d.id.clone()).collect();
                self.docs.extend(saved);
            }
            self.load_link();
        }
        if self.trash_pending {
            self.save_trash();
            if self.trash_pending {
                return;
            }
        }
        // Prefs can hold a failed write in memory. Only mark the batch saved
        // once the table contents and the list needed to reopen them are on disk.
        self.save_failed = !store::save_edits(&mut self.prefs, &self.docs, &self.unsaved);
        #[cfg(not(target_arch = "wasm32"))]
        if !self.save_failed && !self.pending_imports.is_empty() {
            let mut imports = store::load_imports(&self.prefs);
            for (path, (id, hash, _)) in &self.pending_imports {
                imports.insert(path.clone(), (id.clone(), *hash));
            }
            let deleted = self.deleted.iter().map(|d| &d.doc);
            let kept: std::collections::HashSet<_> = self
                .docs
                .iter()
                .chain(deleted)
                .map(|d| d.id.as_str())
                .collect();
            imports.retain(|_, (id, _)| kept.contains(id.as_str()));
            self.save_failed = !store::save_imports(&mut self.prefs, &imports);
            if !self.save_failed {
                self.pending_imports.clear();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !self.save_failed && self.link.unsaved {
            self.save_link();
        }
        if self.save_failed {
            return;
        }
        self.unsaved.clear();
        // A later trash action in this batch can fail independently.
        #[cfg(target_arch = "wasm32")]
        self.finish_drafts();
        #[cfg(not(target_arch = "wasm32"))]
        self.tables_saved();
    }

    /// Leaves whatever is being edited, keeping it.
    pub fn settle(&mut self, tx: &mut Tx) {
        self.commit(tx);
        self.rename(tx);
        // A filter may have hidden this row while the grid recalculated.
        // Keep the displayed result before switching to a different table.
        if self.doc().preview.borrow().is_none() {
            crate::ui::preview(self, self.doc(), true);
        }
        self.save();
        #[cfg(target_arch = "wasm32")]
        tx.set_confirm_leave(self.save_failed || !self.unsaved.is_empty());
    }

    pub fn select_doc(&mut self, id: &str, tx: &mut Tx) {
        if self.doc().id != id {
            self.settle(tx);
        }
        self.show_selected_doc(id, tx);
    }

    pub(crate) fn show_selected_doc(&mut self, id: &str, tx: &mut Tx) {
        self.swipe.close();
        if self.doc().id == id {
            return;
        }
        if let Some(i) = self.docs.iter().position(|d| d.id == id) {
            self.show(i);
            tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
            tx.blur();
            tx.instant();
        }
    }

    pub fn new_doc(&mut self, title: &str, sheet: Sheet, tx: &mut Tx) {
        self.settle(tx);
        self.show_new_doc(title, sheet, tx);
    }

    /// Opens a new table after the previous one has been settled.
    pub(crate) fn show_new_doc(&mut self, title: &str, sheet: Sheet, tx: &mut Tx) {
        self.swipe.close();
        self.search.clear();
        self.showing_deleted = false;
        self.add_doc(title, sheet);
        self.show(0);
        self.touched(tx);
        tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
        tx.blur();
        tx.instant();
    }

    /// Puts a new table at the top of the list, leaving the open one on screen.
    pub fn add_doc(&mut self, title: &str, sheet: Sheet) {
        let now = now_ms();
        let id = self.next_id(now);
        self.docs.insert(0, Doc::new(id, title.into(), now, sheet));
        self.open += 1;
    }

    fn next_id(&self, mut next: i64) -> String {
        // Recently deleted tables still own their storage keys.
        loop {
            let id = if self.opening {
                format!("offline-{next}")
            } else {
                next.to_string()
            };
            if !self.docs.iter().any(|d| d.id == id) && !self.deleted.iter().any(|d| d.doc.id == id)
            {
                return id;
            }
            next += 1;
        }
    }

    pub fn duplicate_doc(&mut self, id: &str, tx: &mut Tx) {
        self.settle(tx);
        if let Some(d) = self.docs.iter().find(|d| d.id == id) {
            let (title, sheet) = (format!("{} copy", d.title), d.sheet.clone());
            self.new_doc(&title, sheet, tx);
        }
    }

    /// A browser lock may arrive after typing began in another table.
    /// Save earlier edits without committing that draft or moving focus.
    fn prepare_trash(&mut self, id: &str, tx: &mut Tx) -> bool {
        if cfg!(target_arch = "wasm32") && self.doc().id != id && self.pending_input() {
            self.save();
            return true;
        }
        self.settle(tx);
        false
    }

    pub fn delete_doc(&mut self, id: &str, tx: &mut Tx) {
        self.swipe.close();
        #[cfg(target_arch = "wasm32")]
        if !self.browser.writing {
            self.queue(browser::Write::Delete(id.into()));
            tx.instant();
            return;
        }
        self.prepare_trash(id, tx);
        if self.save_failed {
            return;
        }
        if let Some(i) = self.docs.iter().position(|d| d.id == id) {
            self.remove_doc(i, tx);
            self.undeletes.push(id.into());
            #[cfg(target_arch = "wasm32")]
            tx.set_confirm_leave(self.save_failed || self.pending_input());
            #[cfg(not(target_arch = "wasm32"))]
            self.tables_saved();
        }
    }

    fn save_trash(&mut self) {
        self.trash_pending = !store::save_deleted(&mut self.prefs, &self.deleted);
        self.save_failed |= self.trash_pending;
    }

    /// A replacement table or an incoming edit needs the same retry as a local edit.
    fn save_doc(&mut self, i: usize) {
        let doc = &self.docs[i];
        if self.save_failed || !store::save(&mut self.prefs, doc) {
            self.unsaved.push(doc.id.clone());
            self.save_failed = true;
        }
    }

    /// Moves the table at `i` to the deleted ones.
    pub fn remove_doc(&mut self, i: usize, tx: &mut Tx) {
        let was_open = i == self.open;
        let doc = self.docs.remove(i);
        self.deleted.insert(0, Deleted { doc, at: now_ms() });
        self.save_trash();
        let replacement = self.docs.is_empty();
        if replacement {
            self.add_doc("", Sheet::default());
            self.save_doc(0);
        }
        if !self.save_failed {
            self.save_failed = !store::save_ids(&mut self.prefs, &self.docs);
        }
        #[cfg(target_arch = "wasm32")]
        if self.save_failed {
            // Keep the replacement until both its payload and index are durable.
            if replacement && self.unsaved.is_empty() {
                self.unsaved.push(self.docs[0].id.clone());
            }
            self.browser.pending_delete = Some(self.deleted[0].doc.id.clone());
            self.trash_pending = true;
        }
        if was_open {
            self.show(i.min(self.docs.len() - 1));
            tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
        } else if i < self.open {
            self.open -= 1;
        }
    }

    /// Puts a deleted table back in the list where its date places it, and opens it.
    pub fn restore(&mut self, id: &str, tx: &mut Tx) {
        self.change_deleted(id, tx, Self::restore_now);
    }

    fn change_deleted(&mut self, id: &str, tx: &mut Tx, action: fn(&mut Self, &str, &mut Tx)) {
        #[cfg(target_arch = "wasm32")]
        if let Some(d) = self.deleted.iter().find(|d| d.doc.id == id) {
            self.swipe.close();
            tx.instant();
            self.queue(browser::Write::Trash(id.into(), d.at, action));
        }
        #[cfg(not(target_arch = "wasm32"))]
        action(self, id, tx);
    }

    fn restore_now(&mut self, id: &str, tx: &mut Tx) {
        let Some(k) = self.deleted.iter().position(|d| d.doc.id == id) else {
            return;
        };
        self.swipe.close();
        let keep_focus = self.prepare_trash(id, tx);
        if self.save_failed {
            return;
        }
        // A later retry outside the lock must not make a purged id live.
        #[cfg(target_arch = "wasm32")]
        if !store::restore_id(&mut self.prefs, id) {
            browser::warn("Couldn’t recover this table. It’s still in Recently Deleted.");
            return;
        }
        self.undeletes.retain(|u| u != id);
        let doc = self.deleted.remove(k).doc;
        if self.deleted.is_empty() {
            self.showing_deleted = false;
        }
        let i = (self.docs.iter())
            .position(|d| d.modified < doc.modified)
            .unwrap_or(self.docs.len());
        self.docs.insert(i, doc);
        #[cfg(target_arch = "wasm32")]
        self.save_trash();
        #[cfg(not(target_arch = "wasm32"))]
        self.save_restore();
        #[cfg(not(target_arch = "wasm32"))]
        self.tables_saved();
        #[cfg(target_arch = "wasm32")]
        tx.set_confirm_leave(self.save_failed || keep_focus);
        if keep_focus {
            self.open += usize::from(i <= self.open);
            return;
        }
        self.show(i);
        tx.scroll_to_instant(grid::SCROLLER, 0.0, 0.0);
        tx.blur();
        tx.instant();
    }

    // Keep the on-disk recovery entry until the live list includes the
    // table. On restart load_deleted also ignores already-live ids.
    #[cfg(not(target_arch = "wasm32"))]
    fn save_restore(&mut self) {
        if self.save_failed {
            return;
        }
        self.save_failed = !store::save_ids(&mut self.prefs, &self.docs);
        if !self.save_failed {
            self.save_trash();
        }
    }

    /// Deletes a deleted table for good.
    pub fn purge(&mut self, id: &str, tx: &mut Tx) {
        self.change_deleted(id, tx, Self::purge_now);
    }

    fn purge_now(&mut self, id: &str, tx: &mut Tx) {
        self.prepare_trash(id, tx);
        if !self.deleted.iter().any(|d| d.doc.id == id) {
            return;
        }
        // A web restore never leaves a pending live index. A verified old
        // deletion can free quota even when an ordinary edit failed to save.
        if self.save_failed
            && !((self.trash_pending || cfg!(target_arch = "wasm32"))
                && store::already_deleted(&mut self.prefs, id))
        {
            return;
        }
        self.swipe.close();
        if !store::remove(&mut self.prefs, id) {
            self.save_failed = true;
            return;
        }
        self.undeletes.retain(|u| u != id);
        self.deleted.retain(|d| d.doc.id != id);
        self.save_trash();
        if self.save_failed && !self.trash_pending {
            self.save();
        }
        if self.deleted.is_empty() {
            self.showing_deleted = false;
        }
    }

    /// Whether a table has edits still to be written.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_unsaved(&self, id: &str) -> bool {
        self.unsaved.iter().any(|u| u == id)
    }

    /// Whether the title field holds a name still being typed.
    pub fn is_renaming(&self) -> bool {
        self.title.text.trim() != self.doc().title
    }

    fn pending_input(&self) -> bool {
        self.is_renaming()
            || self
                .editing
                .as_ref()
                .is_some_and(|e| self.input.text != self.sheet().input(e.pos))
    }

    /// Replaces a table with a version from elsewhere, or adds it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn take(&mut self, id: &str, saved: store::Saved) {
        let (title, modified) = (saved.title.clone(), saved.modified);
        let sheet = saved.sheet();
        let Some(i) = self.docs.iter().position(|d| d.id == id) else {
            self.docs.push(Doc::new(id.into(), title, modified, sheet));
            self.save_doc(self.docs.len() - 1);
            // An edit elsewhere outlives deleting it here.
            if self.deleted.iter().any(|d| d.doc.id == id) {
                self.deleted.retain(|d| d.doc.id != id);
                self.undeletes.retain(|u| u != id);
                self.save_restore();
            }
            return;
        };
        if i == self.open && !self.is_renaming() {
            self.title = TextEdit::new(title.clone());
        }
        self.docs[i].preview.take();
        let doc = &mut self.docs[i];
        doc.modified = modified;
        let old = (doc.title != title).then(|| std::mem::replace(&mut doc.title, title));
        let before = std::mem::replace(&mut doc.sheet, sheet);
        doc.remember(Snapshot::Whole(before), old);
        self.save_doc(i);
        if i == self.open {
            self.recalc();
            self.band = grid::band(self);
        }
    }

    /// Takes the title field's text as the open table's name.
    pub fn rename(&mut self, tx: &mut Tx) {
        let title = self.title.text.trim().to_string();
        if title != self.doc().title {
            self.update_at(self.open, Some(&title), tx, |_| {});
        }
    }

    /// The tables that match the search, in list order.
    pub fn listed(&self) -> impl Iterator<Item = &Doc> {
        let matches = self.search_filter();
        let docs: Box<dyn Iterator<Item = &Doc>> = if self.showing_deleted {
            Box::new(self.deleted.iter().map(|d| &d.doc))
        } else {
            Box::new(self.docs.iter())
        };
        docs.filter(move |d| matches(d))
    }

    pub fn search_filter(&self) -> impl Fn(&Doc) -> bool {
        let q = self.search.text.trim().to_lowercase();
        move |d| {
            q.is_empty()
                || d.title.to_lowercase().contains(&q)
                || d.sheet
                    .cells()
                    .values()
                    .any(|c| c.input.to_lowercase().contains(&q))
        }
    }
}
