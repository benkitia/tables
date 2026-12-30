//! Rune stores all the tables in one localStorage value. Keep its read,
//! edits and write under one Web Lock, including the delayed UI callback.

use std::cell::OnceCell;
use std::collections::HashSet;

use rune::AppHandle;
use wasm_bindgen::prelude::*;

use super::{App, Sheet, Tx, now_ms, store};
use crate::store::version;

#[derive(Default)]
pub(super) struct State {
    pub(super) indexes: (Option<String>, String),
    pub(super) pending_delete: Option<String>,
    pub(super) writing: bool,
    pub(super) queued: Vec<Write>,
    pub(super) replay: bool,
    pub(super) backups: Vec<String>,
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
    fn checkpoint(payload: &str) -> Option<String>;
    pub(super) fn drafts() -> Vec<String>;
    #[wasm_bindgen(catch)]
    fn draft(key: &str) -> Result<Option<String>, JsValue>;
    fn forget(keys: Vec<String>);
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Draft {
    id: String,
    prior: Option<u64>,
    published: bool,
    saved: store::Saved,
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
    pub(crate) fn pagehide(&mut self, tx: &mut Tx) {
        self.settle(tx);
        if self.unsaved.is_empty() {
            return;
        }
        let live = self.browser.indexes.0.as_deref().unwrap_or_default();
        let pending: Vec<_> = self
            .docs
            .iter()
            .filter(|d| self.unsaved.contains(&d.id))
            .map(|d| Draft {
                id: d.id.clone(),
                prior: d.persisted.get(),
                // A payload can be durable before its first index write.
                published: live.split_whitespace().any(|id| id == d.id),
                saved: store::Saved::of(d),
            })
            .collect();
        let record = (&self.browser.backups, pending);
        if let Some(key) = checkpoint(&serde_json::to_string(&record).unwrap()) {
            self.browser.backups.push(key);
        }
    }

    pub(super) fn finish_drafts(&mut self) {
        if !self.browser.backups.is_empty() {
            forget(std::mem::take(&mut self.browser.backups));
        }
    }

    /// Recover under the lock. A stale draft must not undo a later deletion
    /// or replace edits another tab made while this one was closing.
    fn recover_drafts(&mut self) -> bool {
        if !self.browser.replay {
            return true;
        }
        // Two reloads may have started together. The first can finish recovery
        // while the second waits for the lock, even without changing any ids.
        let opening = self.open == 0 && self.unsaved.is_empty() && !self.pending_input();
        if opening && let Some(docs) = store::load(&self.prefs).filter(|d| !d.is_empty()) {
            self.docs = docs;
        }
        // A failed replay can be edited and closed again. The new record
        // supersedes this tab's prior records regardless of storage key order.
        let mut replaced = HashSet::new();
        let mut records = Vec::new();
        // A second close may have superseded an entry while we waited.
        for key in drafts() {
            let Ok(raw) = draft(&key) else { return false };
            if let Some((older, entries)) =
                raw.and_then(|s| serde_json::from_str::<(Vec<String>, Vec<Draft>)>(&s).ok())
            {
                replaced.extend(older);
                records.push((key, entries));
            }
        }
        self.browser.replay = false;
        for (key, entries) in records.into_iter().rev() {
            self.browser.backups.push(key.clone());
            if replaced.contains(&key) {
                continue;
            }
            for Draft {
                mut id,
                mut prior,
                published,
                saved,
            } in entries
            {
                let current = self.prefs.get::<String>(&store::key(&id));
                let mut at = self.docs.iter().position(|d| d.id == id);
                let payload = saved.json();
                let already_saved = current.as_ref() == Some(&payload);
                if at.is_some_and(|i| {
                    already_saved
                        || (self.unsaved.contains(&id)
                            && store::Saved::of(&self.docs[i]).json() == payload)
                }) {
                    continue;
                }
                if (!already_saved && current.as_deref().map(version) != prior)
                    || (published && at.is_none())
                    || self.deleted.iter().any(|d| d.doc.id == id)
                    || self.unsaved.contains(&id)
                    || (at == Some(self.open) && self.pending_input())
                {
                    // Replaying after a failed cleanup must find the same copy.
                    id = format!("recovered-{}-{}", version(&key), version(&id));
                    if self.docs.iter().any(|d| d.id == id)
                        || self.deleted.iter().any(|d| d.doc.id == id)
                    {
                        continue;
                    }
                    at = None;
                    prior = None;
                    self.notice = Some("Another tab changed this table. Your edits are in a copy.");
                }
                self.unsaved.push(id.clone());
                let doc = store::Doc::new(id, saved.title.clone(), saved.modified, saved.sheet());
                doc.persisted.set(prior);
                if let Some(i) = at {
                    self.docs[i] = doc;
                    if !opening && i == self.open {
                        self.show(i);
                    }
                } else {
                    self.docs.push(doc);
                }
            }
        }
        self.browser.backups.sort_by_key(|k| !replaced.contains(k));
        if opening {
            self.docs.sort_by_key(|d| std::cmp::Reverse(d.modified));
            self.show(0);
        }
        true
    }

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
        if self.opening {
            self.browser.replay = true;
        }
        // Two tabs can both have started offline with the same temporary id.
        // Use the same collision handling as for two ordinary new tables.
        self.opening = false;
        self.reconcile(&mut pending);
        if !self.recover_drafts() {
            self.browser.writing = false;
            self.save_failed = true;
            return;
        }
        if self.browser.indexes.0.is_none() {
            self.unsaved = self.docs.iter().map(|d| d.id.clone()).collect();
        }
        if self.unsaved.is_empty() {
            self.finish_drafts();
        }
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
                && live.contains(id)
                && self
                    .prefs
                    .get::<String>(&store::key(id))
                    .is_some_and(|raw| raw == store::Saved::of(&self.docs[i]).json())
            {
                // Another tab completed the very same interrupted save.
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
