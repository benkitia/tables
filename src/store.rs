//! The tables a person keeps, saved as they work: a preferences file natively, `localStorage` in
//! a browser.

#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use rune::prefs::Prefs;
use serde::{Deserialize, Serialize};

use crate::engine::{Cell, Pos, Sheet, Style, sheet::Snapshot};
#[cfg(not(target_arch = "wasm32"))]
use crate::sync::Synced;

const UNDO_LIMIT: usize = 200;

/// Only a change that renamed the table swaps its title on undo.
pub struct Revision {
    pub snapshot: Snapshot,
    pub sel: Selection,
    pub title: Option<String>,
}

/// Static previews keep only their text. Timed ones can refresh a single word
/// without rerolling an unrelated random result displayed in the grid.
#[derive(Default)]
pub struct Preview {
    pub text: String,
    /// Only rows through the third visible word can trigger a refresh.
    pub through: usize,
    pub rows: Vec<PreviewRow>,
}

pub struct PreviewRow {
    pub text: String,
    pub valid: Option<std::ops::Range<i64>>,
}

pub struct Doc {
    pub id: String,
    pub title: String,
    /// The payload this tab actually loaded or saved. Refreshing the shared
    /// preferences for an unrelated table does not change this version.
    #[cfg(target_arch = "wasm32")]
    pub persisted: std::cell::Cell<Option<u64>>,
    pub preview: std::cell::RefCell<Option<Preview>>,
    /// Milliseconds since 1970, UTC.
    pub modified: i64,
    pub sheet: Sheet,
    pub undo: Vec<Revision>,
    pub redo: Vec<Revision>,
    pub sel: Selection,
}

/// The active cell, and the opposite corner of the rectangle selected from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub active: Pos,
    pub far: Pos,
}

impl Selection {
    pub const fn cell(p: Pos) -> Self {
        Self { active: p, far: p }
    }

    pub fn rect(&self) -> crate::engine::Rect {
        crate::engine::Rect::new(self.active, self.far)
    }
}

impl Doc {
    pub fn new(id: String, title: String, modified: i64, sheet: Sheet) -> Self {
        Self {
            id,
            title,
            #[cfg(target_arch = "wasm32")]
            persisted: Default::default(),
            preview: Default::default(),
            modified,
            sheet,
            undo: Vec::new(),
            redo: Vec::new(),
            sel: Selection::cell(Pos::new(0, 0)),
        }
    }

    /// Keeps one undo step for an edit, including versions taken from the folder.
    pub fn remember(&mut self, snapshot: Snapshot, title: Option<String>) {
        self.undo.push(Revision {
            snapshot,
            sel: self.sel,
            title,
        });
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.select(self.sel);
    }

    /// Selects as much of `sel` as is on the sheet.
    pub fn select(&mut self, sel: Selection) {
        let (cols, rows) = (self.sheet.cols(), self.sheet.rows());
        let clamp = |p: Pos| Pos::new(p.col.min(cols - 1), p.row.min(rows - 1));
        self.sel = Selection {
            active: clamp(sel.active),
            far: clamp(sel.far),
        };
    }
}

/// A table as written to disk.
#[derive(Clone, Serialize, Deserialize)]
pub struct Saved {
    pub title: String,
    pub modified: i64,
    header: bool,
    widths: Vec<(u32, f32)>,
    cells: Vec<(u32, u32, String, Style)>,
}

impl Saved {
    pub fn of(doc: &Doc) -> Self {
        Self {
            title: doc.title.clone(),
            modified: doc.modified,
            header: doc.sheet.header,
            widths: doc.sheet.widths().iter().map(|(c, w)| (*c, *w)).collect(),
            cells: doc
                .sheet
                .cells()
                .iter()
                .map(|(p, c)| (p.col, p.row, c.input.to_string(), c.style))
                .collect(),
        }
    }

    pub fn parse(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }

    pub fn json(&self) -> String {
        serde_json::to_string(self).expect("a table has no maps with odd keys")
    }

    pub fn sheet(self) -> Sheet {
        let mut sheet = Sheet::default();
        sheet.header = self.header;
        for (col, w) in self.widths {
            sheet.set_width(col, w);
        }
        for (col, row, input, style) in self.cells {
            sheet.put(
                Pos::new(col, row),
                Cell {
                    input: input.into(),
                    style,
                },
            );
        }
        sheet
    }
}

const IDS: &str = "tables";

pub(crate) fn key(id: &str) -> String {
    format!("table.{id}")
}

/// An empty Prefs can mean a read error. Removing the unused empty-id key
/// reloads under the store's lock and returns an error if it is unavailable.
pub fn ready(prefs: &mut Prefs) -> bool {
    prefs.contains(IDS) || refresh(prefs)
}

pub fn refresh(prefs: &mut Prefs) -> bool {
    prefs.remove(&key("")).is_ok()
}

#[cfg(target_arch = "wasm32")]
pub fn version(raw: &str) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut hash = DefaultHasher::new();
    hash.write(raw.as_bytes());
    hash.finish()
}

pub fn read_doc(prefs: &Prefs, id: &str) -> Option<Doc> {
    let raw = prefs.get::<String>(&key(id))?;
    let saved = Saved::parse(&raw)?;
    let (title, modified) = (saved.title.clone(), saved.modified);
    let doc = Doc::new(id.into(), title, modified, saved.sheet());
    #[cfg(target_arch = "wasm32")]
    doc.persisted.set(Some(version(&raw)));
    Some(doc)
}

pub fn load(prefs: &Prefs) -> Option<Vec<Doc>> {
    let ids: String = prefs.get(IDS)?;
    Some(
        ids.split_whitespace()
            .filter_map(|id| read_doc(prefs, id))
            .collect(),
    )
}

#[cfg(target_arch = "wasm32")]
pub fn indexes(prefs: &Prefs) -> (Option<String>, String) {
    (prefs.get(IDS), prefs.get(DELETED).unwrap_or_default())
}

pub fn save(prefs: &mut Prefs, doc: &Doc) -> bool {
    let raw = Saved::of(doc).json();
    let saved = prefs.set(&key(&doc.id), &raw).is_ok();
    #[cfg(target_arch = "wasm32")]
    if saved {
        doc.persisted.set(Some(version(&raw)));
    }
    saved
}

/// Every table as written, by id.
#[cfg(not(target_arch = "wasm32"))]
pub fn raw(prefs: &Prefs) -> BTreeMap<String, String> {
    let ids: String = prefs.get(IDS).unwrap_or_default();
    ids.split_whitespace()
        .filter_map(|id| Some((id.to_string(), prefs.get(&key(id))?)))
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
const FOLDER: &str = "folder";
#[cfg(not(target_arch = "wasm32"))]
const SYNCED: &str = "synced";

/// The folder tables are kept in step with, and what was last agreed with it.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_link(prefs: &Prefs) -> (Option<PathBuf>, Synced) {
    let synced = prefs.get::<String>(SYNCED);
    (
        prefs.get::<String>(FOLDER).map(PathBuf::from),
        (synced.and_then(|s| serde_json::from_str(&s).ok())).unwrap_or_default(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_link(prefs: &mut Prefs, dir: Option<&Path>, synced: &Synced) -> bool {
    let Some(dir) = dir else {
        return prefs.remove(FOLDER).is_ok() && prefs.remove(SYNCED).is_ok();
    };
    let synced = serde_json::to_string(synced).unwrap_or_default();
    let dir = dir.to_string_lossy().into_owned();
    // Saving the agreement also reloads the folder selected by any other writer.
    prefs.set(SYNCED, &synced).is_ok()
        && (prefs.get::<String>(FOLDER).as_ref() == Some(&dir) || prefs.set(FOLDER, &dir).is_ok())
}

fn ids(docs: &[Doc]) -> String {
    docs.iter()
        .map(|d| d.id.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(not(target_arch = "wasm32"))]
const IMPORTS: &str = "imports";

/// The table last made from each file, by path, with a hash of what the file held. Paths differ
/// between Macs, so this stays out of the tables themselves.
#[cfg(not(target_arch = "wasm32"))]
pub type Imports = BTreeMap<String, (String, u64)>;

#[cfg(not(target_arch = "wasm32"))]
pub fn load_imports(prefs: &Prefs) -> Imports {
    let imports = prefs.get::<String>(IMPORTS);
    (imports.and_then(|s| serde_json::from_str(&s).ok())).unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn save_imports(prefs: &mut Prefs, imports: &Imports) -> bool {
    serde_json::to_string(imports).is_ok_and(|data| prefs.set(IMPORTS, &data).is_ok())
}

pub fn save_ids(prefs: &mut Prefs, docs: &[Doc]) -> bool {
    prefs.set(IDS, &ids(docs)).is_ok()
}

#[cfg(target_arch = "wasm32")]
pub fn restore_id(prefs: &mut Prefs, id: &str) -> bool {
    let Some(ids) = prefs.get::<String>(IDS) else {
        return false;
    };
    prefs.set(IDS, &format!("{ids} {id}")).is_ok()
}

/// Only a successful table write refreshes the cached index. A retry with
/// no table to write still has to commit the current list.
pub fn save_edits(prefs: &mut Prefs, docs: &[Doc], edits: &[String]) -> bool {
    if edits.is_empty() {
        return save_ids(prefs, docs);
    }
    let saved = edits.iter().all(|id| {
        docs.iter()
            .find(|d| d.id == *id)
            .is_some_and(|doc| save(prefs, doc))
    });
    let ids = ids(docs);
    saved && (prefs.get::<String>(IDS).as_ref() == Some(&ids) || prefs.set(IDS, &ids).is_ok())
}

pub fn remove(prefs: &mut Prefs, id: &str) -> bool {
    prefs.remove(&key(id)).is_ok()
}

/// A deleted table, kept for a while in case it's wanted back.
pub struct Deleted {
    pub doc: Doc,
    /// When it was deleted, in milliseconds since 1970.
    pub at: i64,
}

/// The deleted tables, which keep their saved copies under the same keys as the others.
const DELETED: &str = "deleted";

/// A failed trash write can still be in memory. Refresh under the store
/// lock before letting a purge make room for a pending deletion.
pub fn already_deleted(prefs: &mut Prefs, id: &str) -> bool {
    refresh(prefs)
        && prefs
            .get::<String>(IDS)
            .is_some_and(|live| !live.split_whitespace().any(|s| s == id))
        && prefs.get::<String>(DELETED).is_some_and(|list| {
            list.split_whitespace()
                .any(|s| s.split_once(':').is_some_and(|(k, _)| k == id))
        })
}

/// How long a deleted table is kept.
pub const KEEP_MS: i64 = 30 * 86_400_000;

/// The deleted tables, newest first. Ones kept their full time are deleted for good.
pub fn load_deleted(prefs: &mut Prefs, now: i64) -> Vec<Deleted> {
    read_deleted(prefs, now, cfg!(not(target_arch = "wasm32")))
}

pub fn read_deleted(prefs: &mut Prefs, now: i64, cleanup: bool) -> Vec<Deleted> {
    let list: String = prefs.get(DELETED).unwrap_or_default();
    if list.is_empty() {
        return Vec::new();
    }
    let live: String = prefs.get(IDS).unwrap_or_default();
    let mut kept = Vec::new();
    for item in list.split_whitespace() {
        let Some((id, at)) = item.split_once(':') else {
            continue;
        };
        // One that came back from elsewhere is in the list again.
        if live.split_whitespace().any(|l| l == id) {
            continue;
        }
        let at = at.parse().unwrap_or(now);
        if now.saturating_sub(at) < KEEP_MS
            && let Some(doc) = read_doc(prefs, id)
        {
            kept.push(Deleted { doc, at });
        } else if cleanup {
            remove(prefs, id);
        }
    }
    let cleaned = deleted_list(&kept);
    if cleanup && cleaned != list {
        let _ = prefs.set(DELETED, &cleaned);
    }
    kept
}

pub fn deleted_list(deleted: &[Deleted]) -> String {
    let list: Vec<String> = (deleted.iter())
        .map(|d| format!("{}:{}", d.doc.id, d.at))
        .collect();
    list.join(" ")
}

pub fn save_deleted(prefs: &mut Prefs, deleted: &[Deleted]) -> bool {
    prefs.set(DELETED, &deleted_list(deleted)).is_ok()
}
