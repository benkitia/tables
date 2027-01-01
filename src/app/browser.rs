//! Rune stores all the tables in one localStorage value. Keep its read,
//! edits and write under one Web Lock, including the delayed UI callback.

use std::cell::OnceCell;
use std::collections::HashSet;

use rune::AppHandle;
use wasm_bindgen::prelude::*;

use super::{App, Sheet, Tx, now_ms, store};

#[derive(Default)]
pub(super) struct State {
    pub(super) indexes: (Option<String>, String),
    pub(super) pending_delete: Option<String>,
    pub(super) writing: bool,
    pub(super) queued: Vec<Write>,
}

pub(super) enum Write {
    Save,
    Prune,
    Delete(String),
    Trash(String, i64, fn(&mut App, &str, &mut Tx)),
}

thread_local! {
    static HANDLE: OnceCell<AppHandle<App>> = const { OnceCell::new() };
}

#[wasm_bindgen(module = "/src/browser.js")]
extern "C" {
    fn acquire(ready: JsValue);
    fn held(ticket: u32) -> bool;
    fn release(ticket: u32);
    pub(super) fn warn(message: &str);
}

pub fn start(handle: AppHandle<App>) {
    HANDLE.with(|h| h.set(handle).ok());
}

fn request() {
    acquire(Closure::once_into_js(move |ticket: u32| {
        HANDLE.with(|h| {
            h.get().unwrap().update(move |app, tx| {
                app.write(held(ticket), tx);
                release(ticket);
            });
        });
    }));
}

impl App {
    pub(super) fn queue(&mut self, write: Write) {
        let pending = &mut self.browser.queued;
        if pending.is_empty() {
            request();
        } else if matches!(write, Write::Save) && pending.iter().any(|w| matches!(w, Write::Save)) {
            return;
        }
        pending.push(write);
    }

    fn write(&mut self, locked: bool, tx: &mut Tx) {
        let mut pending = std::mem::take(&mut self.browser.queued);
        if !locked || !store::refresh(&mut self.prefs) {
            self.save_failed |= pending.iter().any(|w| matches!(w, Write::Save));
            if pending
                .iter()
                .any(|w| matches!(w, Write::Delete(_) | Write::Trash(..)))
            {
                warn("Couldn’t access the shared library. Please try again.");
            }
            return;
        }
        self.browser.writing = true;
        // Two tabs can both have started offline with the same temporary id.
        // Use the same collision handling as for two ordinary new tables.
        self.opening = false;
        self.reconcile(&mut pending);
        for write in pending {
            match write {
                Write::Save => self.save(),
                Write::Delete(id) => self.delete_doc(&id, tx),
                Write::Trash(id, at, action) => {
                    // A new deletion of the same id is a different recovery entry.
                    if self.deleted.iter().any(|d| d.doc.id == id && d.at == at) {
                        action(self, &id, tx);
                    }
                }
                Write::Prune => (),
            }
            // Prefs caches even a rejected write. A second restore in this
            // batch must never append to the live index of a failed restore.
            if !self.prefs.last_save_ok() && !store::refresh(&mut self.prefs) {
                self.save_failed = true;
                break;
            }
        }
        self.browser.writing = false;
        if !self.save_failed {
            self.browser.pending_delete = None;
            self.browser.indexes = store::indexes(&self.prefs);
        }
    }

    /// Only merge membership when it changed. Most saves need no table reads.
    fn reconcile(&mut self, writes: &mut [Write]) {
        let current = store::indexes(&self.prefs);
        if current.0.is_none() && self.browser.indexes.0.is_none() {
            // A different tab might have finished the first launch while we waited.
            self.unsaved = self.docs.iter().map(|d| d.id.clone()).collect();
            return;
        }
        if current == self.browser.indexes
            && !self.save_failed
            && !writes
                .iter()
                .any(|w| matches!(w, Write::Prune | Write::Trash(..)))
        {
            return;
        }
        let before = std::mem::replace(&mut self.browser.indexes, current);
        let known: HashSet<_> = before
            .0
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        let ids = self.browser.indexes.0.as_deref().unwrap_or_default();
        let live: HashSet<_> = ids.split_whitespace().collect();
        let mut deleted = store::read_deleted(&mut self.prefs, now_ms(), true);
        for d in &mut deleted {
            if let Some(old) = self.deleted.iter_mut().find(|old| {
                old.doc.id == d.doc.id && old.at == d.at && old.doc.modified == d.doc.modified
            }) {
                std::mem::swap(d, old);
            }
        }
        let pending = &mut self.browser.pending_delete;
        if let Some(id) = pending {
            if !live.contains(id.as_str()) {
                *pending = None;
            } else if let Some(i) = self.deleted.iter().position(|d| d.doc.id == *id) {
                deleted.insert(0, self.deleted.remove(i));
            }
        }
        self.undeletes.retain(|id| {
            pending.as_ref() == Some(id)
                || self.deleted.iter().any(|old| {
                    old.doc.id == *id && deleted.iter().any(|d| d.doc.id == *id && d.at == old.at)
                })
        });
        self.deleted = deleted;
        self.showing_deleted &= !self.deleted.is_empty();

        let editing = self.pending_input();
        let mut closed = false;
        for i in (0..self.docs.len()).rev() {
            let id = self.docs[i].id.as_str();
            let dirty = self.unsaved.iter().position(|s| s == id);
            let local = dirty.is_some() || (i == self.open && editing);
            let existing = known.contains(id);
            if existing && live.contains(id) {
                continue;
            }
            if !existing
                && local
                && !live.contains(id)
                && !self.deleted.iter().any(|d| d.doc.id == id)
            {
                if dirty.is_none() {
                    self.unsaved.push(id.to_owned());
                }
                continue;
            }
            if local {
                // Keep a conflicting edit without reviving a deleted id.
                let mut next = now_ms();
                let mut copy = self.next_id(next);
                while live.contains(copy.as_str()) {
                    next += 1;
                    copy = self.next_id(next);
                }
                if let Some(j) = dirty {
                    self.unsaved[j] = copy.clone();
                } else {
                    self.unsaved.push(copy.clone());
                }
                for write in &mut *writes {
                    if let Write::Delete(target) = write
                        && target == id
                    {
                        *target = copy.clone();
                    }
                }
                self.docs[i].id = copy;
                self.notice = Some("Another tab changed this table. Your edits are in a copy.");
            } else {
                self.docs.remove(i);
                closed |= i == self.open;
                if i < self.open {
                    self.open -= 1;
                }
            }
        }
        for id in ids.split_whitespace() {
            if self.browser.pending_delete.as_deref() != Some(id)
                && !self.docs.iter().any(|d| d.id == id)
                && let Some(doc) = store::read_doc(&self.prefs, id)
            {
                self.docs.push(doc);
            }
        }
        if self.docs.is_empty() {
            self.add_doc("", Sheet::default());
        }
        if closed {
            self.show(0);
        }
    }
}
