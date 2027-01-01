//! Keeps the tables in step with a folder, such as one Dropbox or iCloud Drive carries between
//! Macs. Each table is one file there.
//!
//! The app always works from its own copy, so it opens at once and works offline. A thread
//! compares that copy with the folder and with what the two last agreed on, which tells an edit
//! here from an edit there. A table changed on both sides is kept twice.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, SystemTime};

use rune::{AppHandle, PopupItem, PopupMenu, Tx};

use crate::app::{App, now_ms};
use crate::samples;
use crate::store::{self, Saved};

const EXT: &str = "table";
/// How often the folder is checked for changes from elsewhere.
const TICK: Duration = Duration::from_secs(2);
/// How long a changed folder must hold still before it's read, so half-copied files aren't.
const SETTLE: Duration = Duration::from_millis(700);
/// How long quitting waits for the last edits to reach the folder.
const FLUSH: Duration = Duration::from_secs(2);

/// What each table held, as a hash, when this Mac and the folder last agreed.
pub type Synced = BTreeMap<String, u64>;

/// The app's side of the connection.
#[derive(Default)]
pub struct Link {
    pub dir: Option<PathBuf>,
    /// Why the folder can't be used right now.
    pub trouble: Option<String>,
    synced: Synced,
    pub unsaved: bool,
    /// Opening a picker supersedes older dialogs. Only a confirmed choice
    /// supersedes a folder the worker is already checking.
    picker: u64,
    choice: u64,
    worker: Option<Sender<Msg>>,
}

enum Msg {
    /// The tables as saved, after any change to them. `None` when there is no folder.
    Saved(Option<Snapshot>),
    /// Keep tables in this folder, or a new one inside it.
    Choose(PathBuf, u64),
    /// Write what can be written now.
    Flush(Sender<Synced>),
    /// Changes the app accepted, and whether that was all of them.
    Applied(Vec<(String, Option<u64>)>, bool),
}

#[derive(Clone)]
pub struct Snapshot {
    pub dir: PathBuf,
    synced: Synced,
    tables: BTreeMap<String, String>,
    /// Reuse a hash (or failed parse) while the table's saved bytes are unchanged.
    hashes: std::cell::RefCell<BTreeMap<String, Option<u64>>>,
}

/// What a round of comparing asks of the app.
pub struct Work {
    dir: PathBuf,
    synced: Synced,
    changes: Vec<Change>,
    trouble: Option<String>,
}

struct Change {
    id: String,
    /// What the app had when compared. If that has moved on, the change waits for another round.
    had: Option<String>,
    /// The folder's hash, or None for a deletion.
    incoming: Option<u64>,
    to: To,
}

enum To {
    Take(Saved),
    /// Take the folder's version, and keep this Mac's as a second table.
    KeepBoth(Saved),
    Remove,
}

type Stamp = (Option<SystemTime>, u64);
type FileEntry = (Stamp, Option<(u64, Saved)>);

/// The worker's side: what it has seen in the folder.
#[derive(Default)]
pub struct Syncer {
    seen: BTreeMap<String, Stamp>,
    /// Files as last read, with the stamp they had. `None` for one that can't be read.
    files: BTreeMap<String, FileEntry>,
    synced: Synced,
    trouble: Option<String>,
    /// A flush left the app without the latest status.
    pending_status: bool,
    /// There is more to do without waiting for a change.
    pub again: bool,
}

impl Syncer {
    pub fn new(synced: Synced) -> Self {
        Self {
            synced,
            again: true,
            ..Self::default()
        }
    }

    /// On a timer tick only, an unchanged folder needs no parsing or hashing. A pending
    /// comparison or a read error still needs another try, even with the same timestamps.
    fn idle(&self, dir: &Path) -> bool {
        !self.again && self.trouble.is_none() && scan(dir).is_ok_and(|found| found == self.seen)
    }

    /// Compares the folder with the app's tables, and writes what changed here. Returns what the
    /// app has to do, if anything. `now` skips waiting for a changed folder to hold still.
    pub fn round(&mut self, snap: &Snapshot, now: bool) -> Option<Work> {
        self.again = false;
        let before = (self.synced.clone(), self.trouble.clone());
        let changes = match self.compare(snap, now) {
            Ok(changes) => changes,
            Err(e) => {
                self.trouble = Some(explain(&e).into());
                Vec::new()
            }
        };
        let changed = self.pending_status
            || !changes.is_empty()
            || before.0 != self.synced
            || before.1 != self.trouble;
        self.pending_status = now && changed;
        self.again |= self.pending_status;
        changed.then(|| Work {
            dir: snap.dir.clone(),
            synced: self.synced.clone(),
            changes,
            trouble: self.trouble.clone(),
        })
    }

    fn compare(&mut self, snap: &Snapshot, now: bool) -> io::Result<Vec<Change>> {
        let found = scan(&snap.dir)?;
        if found != self.seen {
            self.seen = found;
            if !now {
                self.again = true;
                return Ok(Vec::new());
            }
        }
        if self.adopt_strays(&snap.dir)? {
            self.again = true;
            return Ok(Vec::new());
        }
        self.read(&snap.dir);
        self.trouble = None;
        if self.files.values().any(|(_, f)| f.is_none()) {
            self.trouble = Some("Some tables can’t be read yet".into());
        }
        if self.files.is_empty() {
            // The app never leaves a folder empty, so this one was reset or swapped. Fill it
            // again instead of taking every table to be deleted.
            self.synced.clear();
        }

        let mut changes = Vec::new();
        let mut gone = Vec::new();
        let mut hashes = snap.hashes.borrow_mut();
        let ids: BTreeSet<&String> = (snap.tables.keys())
            .chain(self.files.keys())
            .chain(self.synced.keys())
            .collect();
        for id in ids.into_iter().cloned().collect::<Vec<_>>() {
            let there = match self.files.get(&id) {
                Some((_, None)) => continue,
                Some((_, Some(entry))) => Some(entry),
                None => None,
            };
            let had = snap.tables.get(&id);
            let a = had.and_then(|json| {
                hashes.get(&id).copied().unwrap_or_else(|| {
                    let result = Saved::parse(json).map(|s| hash(&s));
                    hashes.insert(id.clone(), result);
                    result
                })
            });
            if had.is_some() && a.is_none() {
                continue;
            }
            let b = there.map(|(h, _)| *h);
            let base = self.synced.get(&id).copied();
            if a == b {
                match a {
                    Some(h) => self.synced.insert(id, h),
                    None => self.synced.remove(&id),
                };
                continue;
            }
            // Something changed on one side is newer than something deleted on the other.
            let ours = b == base || (b.is_none() && a != base);
            let theirs = a == base || (a.is_none() && b != base);
            if ours {
                if let (Some(json), Some(h)) = (had, a) {
                    self.write(&snap.dir, &id, json, h)?;
                } else {
                    gone.push(id);
                }
                continue;
            }
            let to = match there {
                Some((_, saved)) if theirs => To::Take(saved.clone()),
                Some((_, saved)) => To::KeepBoth(saved.clone()),
                None => To::Remove,
            };
            changes.push(Change {
                id,
                had: had.cloned(),
                incoming: b,
                to,
            });
        }
        // After the writes, so the folder is never empty in between.
        for id in gone {
            if self.unchanged(&snap.dir, &id)? {
                std::fs::remove_file(file(&snap.dir, &id))?;
                self.seen.remove(&name(&id));
                self.files.remove(&id);
                self.synced.remove(&id);
            }
        }
        Ok(changes)
    }

    /// The app made these changes, so both sides now agree on them.
    pub fn accepted(&mut self, work: &[(String, Option<u64>)]) {
        for (id, hash) in work {
            match hash {
                Some(h) => self.synced.insert(id.clone(), *h),
                None => self.synced.remove(id),
            };
        }
    }

    /// Reads the files whose stamps moved.
    fn read(&mut self, dir: &Path) {
        let mut files = BTreeMap::new();
        for (name, stamp) in &self.seen {
            // A file iCloud has yet to download, as macOS 13 shows it.
            if let Some(id) = name.strip_prefix('.') {
                let id = id.split('.').next().unwrap_or_default();
                files.insert(id.to_string(), (*stamp, None));
                continue;
            }
            let id = stem(name);
            if stamp.0.is_none() || tidy_id(id) != id {
                files.insert(id.to_string(), (*stamp, None));
                continue;
            }
            let kept = self.files.remove(id);
            let entry = kept
                .filter(|(s, f)| s == stamp && f.is_some())
                .unwrap_or_else(|| {
                    let text = std::fs::read_to_string(dir.join(name)).ok();
                    let saved = text.as_deref().and_then(Saved::parse);
                    (*stamp, saved.map(|s| (hash(&s), s)))
                });
            files.insert(id.to_string(), entry);
        }
        self.files = files;
    }

    /// Gives files that aren't named for an id, such as `budget (conflicted copy).table`, a table
    /// of their own. Every Mac picks the same name, so they don't each make one.
    fn adopt_strays(&mut self, dir: &Path) -> io::Result<bool> {
        let mut any = false;
        for (name, seen) in self.seen.iter().filter(|(n, _)| !n.starts_with('.')) {
            let was = stem(name);
            let mut id = tidy_id(was);
            if id == was || seen.0.is_none() {
                continue;
            }
            let from = dir.join(name);
            let Some(mut saved) =
                (std::fs::read_to_string(&from).ok()).and_then(|t| Saved::parse(&t))
            else {
                continue;
            };
            if id.is_empty() {
                id = format!("copy-{:x}", hash(&saved));
            }
            saved.title = copy_title(&saved.title);
            if publish_copy(dir, &id, saved.json().as_bytes()).is_err() {
                // Leave the source pending without blocking the other tables.
                continue;
            }
            if stamp(&from)? == *seen {
                std::fs::remove_file(&from)?;
            }
            any = true;
        }
        Ok(any)
    }

    /// Whether a file is still as it was when compared.
    fn unchanged(&mut self, dir: &Path, id: &str) -> io::Result<bool> {
        let current = match stamp(&file(dir, id)) {
            Ok(stamp) => Some(stamp),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let same = current.as_ref() == self.seen.get(&name(id));
        self.again |= !same;
        Ok(same)
    }

    fn write(&mut self, dir: &Path, id: &str, json: &str, hash: u64) -> io::Result<()> {
        if !self.unchanged(dir, id)? {
            return Ok(());
        }
        let path = file(dir, id);
        write_whole(&path, json.as_bytes())?;
        let stamp = stamp(&path)?;
        self.seen.insert(name(id), stamp);
        let saved = Saved::parse(json).map(|s| (hash, s));
        self.files.insert(id.into(), (stamp, saved));
        self.synced.insert(id.into(), hash);
        Ok(())
    }
}

fn name(id: &str) -> String {
    format!("{id}.{EXT}")
}

fn stem(name: &str) -> &str {
    name.strip_suffix(&format!(".{EXT}")).unwrap_or(name)
}

/// Swaps in a finished file, so nothing ever sees half of one.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = path.with_file_name(format!(".tables-{}-{}.tmp", std::process::id(), now_ms()));
    let mut out = std::fs::File::create_new(&part)?;
    out.write_all(bytes)
        .and_then(|()| std::fs::rename(&part, path))
        .inspect_err(|_| drop(std::fs::remove_file(&part)))
}

/// Different conflict names can tidy to the same id. Sync the contents once
/// before publishing, and never replace an existing table.
fn publish_copy(dir: &Path, id: &str, bytes: &[u8]) -> io::Result<()> {
    let part = dir.join(format!(
        ".tables-copy-{}-{}.tmp",
        std::process::id(),
        now_ms()
    ));
    let mut out = std::fs::File::create_new(&part)?;
    let result = (|| {
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        let mut to = file(dir, id);
        let mut suffix = 1;
        loop {
            match publish(&part, &to) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    // A restart between publishing and removing the stray.
                    if std::fs::read(&to)? == bytes {
                        return std::fs::remove_file(&part);
                    }
                    suffix += 1;
                    to = file(dir, &format!("{id}-{suffix}"));
                }
                result => return result,
            }
        }
    })();
    result.inspect_err(|_| drop(std::fs::remove_file(part)))
}

fn publish(part: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    match renamore::rename_exclusive(part, to) {
        Err(e)
            if e.kind() == io::ErrorKind::Unsupported
                || e.raw_os_error() == Some(libc::ENOTSUP) => {}
        result => return result,
    }
    std::fs::hard_link(part, to)?;
    std::fs::remove_file(part)
}

fn file(dir: &Path, id: &str) -> PathBuf {
    dir.join(name(id))
}

fn stamp(path: &Path) -> io::Result<Stamp> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.modified().ok(), meta.len()))
}

/// The table files in a folder.
fn scan(dir: &Path) -> io::Result<BTreeMap<String, Stamp>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let table = match name.strip_prefix('.') {
            Some(rest) => rest.ends_with(&format!(".{EXT}.icloud")),
            None => name.ends_with(&format!(".{EXT}")),
        };
        if table {
            // Keep the name on a metadata error so only this table waits for a retry.
            found.insert(name, stamp(&entry.path()).unwrap_or_default());
        }
    }
    Ok(found)
}

fn tidy_id(stem: &str) -> String {
    stem.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn copy_title(title: &str) -> String {
    let title = if title.is_empty() { "Untitled" } else { title };
    format!("{title} (copy)")
}

/// Hashes everything but the edit time.
fn hash(saved: &Saved) -> u64 {
    let mut saved = saved.clone();
    saved.modified = 0;
    fnv(saved.json().as_bytes())
}

/// FNV-1a. Saved between runs, so it can't be Rust's own hasher, which may change.
pub fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn explain(e: &io::Error) -> &'static str {
    match e.kind() {
        io::ErrorKind::NotFound => "Folder not found",
        io::ErrorKind::PermissionDenied => "No permission for this folder",
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "The disk is full",
        _ => "Can’t use this folder right now",
    }
}

/// The folder tables go in when a person picks `dir`: a new one inside it, unless it's already
/// one for tables.
fn settle_on(dir: &Path) -> io::Result<PathBuf> {
    // Google Drive's own files sit one level down.
    let mine = dir.join("My Drive");
    let dir = if in_cloud_storage(dir) && mine.is_dir() {
        mine
    } else {
        dir.to_path_buf()
    };
    let already = dir.file_name().is_some_and(|n| n == "Tables") || !scan(&dir)?.is_empty();
    let dir = if already { dir } else { dir.join("Tables") };
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn in_cloud_storage(dir: &Path) -> bool {
    dir.parent()
        .is_some_and(|p| p.ends_with("Library/CloudStorage"))
}

/// `GoogleDrive-me@example.com` as people know it.
fn service(folder: &str) -> String {
    match folder.split('-').next().unwrap_or(folder) {
        "GoogleDrive" => "Google Drive".into(),
        name => name.into(),
    }
}

/// The synced drives on this computer.
fn drives() -> Vec<(String, PathBuf)> {
    let Some(home) = std::env::home_dir() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let icloud = home.join("Library/Mobile Documents/com~apple~CloudDocs");
    if icloud.is_dir() {
        found.push(("iCloud Drive".to_string(), icloud));
    }
    let mut others: Vec<(String, PathBuf)> = std::fs::read_dir(home.join("Library/CloudStorage"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    others.sort();
    let dropbox = home.join("Dropbox");
    if dropbox.is_dir() && !others.iter().any(|(n, _)| service(n) == "Dropbox") {
        others.push(("Dropbox".into(), dropbox));
    }
    let twice = |name: &str| others.iter().filter(|(n, _)| service(n) == name).count() > 1;
    found.extend(others.iter().map(|(folder, path)| {
        let name = service(folder);
        let shown = match folder.split_once('-') {
            Some((_, account)) if twice(&name) => format!("{name} ({account})"),
            _ => name,
        };
        (shown, path.clone())
    }));
    found
}

/// What to call the place a folder is in.
fn place(dir: &Path) -> String {
    let parts: Vec<String> = dir
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if parts.iter().any(|p| p == "com~apple~CloudDocs") {
        return "iCloud Drive".into();
    }
    if let Some(i) = parts.iter().position(|p| p == "CloudStorage")
        && let Some(folder) = parts.get(i + 1)
    {
        return service(folder);
    }
    if parts.iter().any(|p| p == "Dropbox") {
        return "Dropbox".into();
    }
    match &parts[..] {
        [.., parent, last] if last == "Tables" && parent != "/" => parent.clone(),
        [.., last] => last.clone(),
        [] => String::new(),
    }
}

/// Starts the thread that does the reading and writing.
pub fn start(app: AppHandle<App>) {
    let (send, inbox) = channel();
    let handle = app.clone();
    app.update(move |app, _| {
        app.link.worker = Some(send);
        app.tables_saved();
    });
    std::thread::spawn(move || work(&handle, &inbox));
}

fn work(app: &AppHandle<App>, inbox: &Receiver<Msg>) {
    let mut snap: Option<Snapshot> = None;
    let mut syncer = Syncer::default();
    let mut waiting = false;
    let mut changed = false;
    loop {
        // While the UI is applying changes, still answer a quit-time flush.
        // Blocking on a separate reply would make the two threads wait on each other.
        let first = if snap.is_none() || waiting {
            inbox.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            inbox.recv_timeout(if syncer.again { SETTLE } else { TICK })
        };
        let mut flushed = Vec::new();
        let mut next = match first {
            Ok(msg) => Some(msg),
            Err(RecvTimeoutError::Timeout) => {
                if snap.as_ref().is_some_and(|s| syncer.idle(&s.dir)) {
                    continue;
                }
                changed = true;
                None
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(msg) = next {
            match msg {
                Msg::Saved(mut new) => {
                    let dir = |s: &Option<Snapshot>| s.as_ref().map(|s| s.dir.clone());
                    if dir(&new) != dir(&snap) {
                        let synced = new.as_ref().map(|s| s.synced.clone());
                        syncer = Syncer::new(synced.unwrap_or_default());
                    } else if let (Some(old), Some(next)) = (&mut snap, &mut new) {
                        let hashes = old.hashes.get_mut();
                        hashes.retain(|id, _| old.tables.get(id) == next.tables.get(id));
                        *next.hashes.get_mut() = std::mem::take(hashes);
                    }
                    snap = new;
                    changed = true;
                }
                Msg::Choose(picked, choice) => {
                    let dir = settle_on(&picked);
                    app.update(move |app, _| {
                        if app.link.choice == choice {
                            match dir {
                                Ok(dir) => app.keep_in(Some(dir)),
                                Err(e) => app.link.trouble = Some(explain(&e).into()),
                            }
                        }
                    });
                }
                Msg::Flush(done) => flushed.push(done),
                Msg::Applied(done, all) => {
                    syncer.accepted(&done);
                    syncer.again |= !all;
                    waiting = false;
                }
            }
            next = inbox.try_recv().ok();
        }
        if flushed.is_empty() && (waiting || !changed) {
            continue;
        }
        changed = false;
        let Some(current) = &snap else { continue };
        let work = syncer.round(current, !flushed.is_empty());
        if !flushed.is_empty() {
            // The app is quitting and waiting. What it has yet to take, it takes next time.
            for done in flushed {
                done.send(syncer.synced.clone()).ok();
            }
            continue;
        }
        if let Some(work) = work {
            waiting = true;
            app.update(move |app, tx| {
                let (done, all) = app.absorb(work, tx);
                if let Some(worker) = &app.link.worker {
                    worker.send(Msg::Applied(done, all)).ok();
                }
            });
        }
    }
}

impl App {
    /// Tells the worker about the tables as just saved.
    pub fn tables_saved(&self) {
        if self.save_failed {
            return;
        }
        if let Some(worker) = &self.link.worker {
            worker.send(Msg::Saved(self.snapshot())).ok();
        }
    }

    /// Discard a stale snapshot. The next successful save reconnects the
    /// worker with both the new tables and their matching sync history.
    fn pause_sync(&self) {
        if let Some(worker) = &self.link.worker {
            worker.send(Msg::Saved(None)).ok();
        }
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        Some(Snapshot {
            dir: self.link.dir.clone()?,
            synced: self.link.synced.clone(),
            tables: store::raw(&self.prefs),
            hashes: Default::default(),
        })
    }

    /// Waits, briefly, for edits to reach the folder before quitting.
    pub fn flush(&mut self) -> bool {
        if let (Some(worker), Some(_)) = (&self.link.worker, &self.link.dir) {
            let (done, wait) = channel();
            if worker.send(Msg::Flush(done)).is_err() {
                return false;
            }
            let Ok(synced) = wait.recv_timeout(FLUSH) else {
                return false;
            };
            // Remember outgoing deletions before quitting. Otherwise a
            // restore on another Mac looks like the old, deleted table.
            self.save_synced(synced);
        }
        true
    }

    fn save_synced(&mut self, synced: Synced) {
        if self.link.unsaved || synced != self.link.synced {
            self.link.synced = synced;
            self.save_link();
        }
    }

    pub fn save_link(&mut self) {
        self.link.unsaved =
            !store::save_link(&mut self.prefs, self.link.dir.as_deref(), &self.link.synced);
        self.save_failed |= self.link.unsaved;
    }

    /// Keeps tables in step with `dir`, or only on this computer. Files in a folder it leaves
    /// stay there for other computers that use it.
    pub fn keep_in(&mut self, dir: Option<PathBuf>) {
        self.link.trouble = None;
        if self.opening {
            // Even "On My Mac" can be a change while the old folder is unknown.
            self.link.dir = dir;
            self.link.unsaved = true;
            return;
        }
        if dir == self.link.dir {
            return;
        }
        // Samples nobody has touched give way to whatever the folder has.
        self.link.synced = samples::all(now_ms())
            .iter()
            .filter(|sample| {
                (self.docs.iter())
                    .any(|d| d.id == sample.id && hash(&Saved::of(d)) == hash(&Saved::of(sample)))
            })
            .map(|d| (d.id.clone(), hash(&Saved::of(d))))
            .collect();
        self.link.dir = dir;
        self.save_link();
        if self.save_failed {
            self.pause_sync();
        } else {
            self.tables_saved();
        }
    }

    pub fn load_link(&mut self) {
        let pending = self.link.unsaved.then(|| self.link.dir.take());
        (self.link.dir, self.link.synced) = store::load_link(&self.prefs);
        // A crash may leave only part of an incoming batch on disk. Agree
        // only to the entries whose new contents or absence survived.
        let staged: Vec<_> = self
            .link
            .synced
            .extract_if(.., |id, _| id.starts_with(['+', '!']))
            .collect();
        if !staged.is_empty() {
            let saved = store::raw(&self.prefs);
            for (tag, h) in staged {
                let id = &tag[1..];
                if tag.starts_with('!') {
                    if !saved.contains_key(id) {
                        self.link.synced.remove(id);
                    }
                } else if saved
                    .get(id)
                    .and_then(|s| Saved::parse(s))
                    .is_some_and(|s| hash(&s) == h)
                {
                    self.link.synced.insert(id.into(), h);
                }
            }
            self.save_link();
        }
        if let Some(dir) = pending {
            self.keep_in(dir);
        }
    }

    /// Takes in what changed in the folder. Returns what it made of each table, and whether that
    /// was everything.
    pub fn absorb(&mut self, mut work: Work, tx: &mut Tx) -> (Vec<(String, Option<u64>)>, bool) {
        if self.link.dir.as_ref() != Some(&work.dir) {
            return (Vec::new(), true);
        }
        if self.save_failed && !work.changes.is_empty() {
            return (Vec::new(), false);
        }
        let mut done = Vec::new();
        let total = work.changes.len();
        if total > 0 {
            let saved = store::raw(&self.prefs);
            work.changes.retain(|change| {
                let id = &change.id;
                let busy = self.doc().id == *id && (self.editing.is_some() || self.is_renaming());
                !self.is_unsaved(id)
                    && saved.get(id) == change.had.as_ref()
                    && !(busy && matches!(change.to, To::Remove))
            });
        }
        if !work.changes.is_empty() {
            // Journal the intended versions alongside the previous agreement
            // in one atomic write. Neither prefix can occur in a tidy_id.
            let mut staged = work.synced.clone();
            for change in &work.changes {
                let tag = if change.incoming.is_some() { '+' } else { '!' };
                staged.insert(format!("{tag}{}", change.id), change.incoming.unwrap_or(0));
            }
            if !store::save_link(&mut self.prefs, Some(&work.dir), &staged) {
                self.save_failed = true;
                self.pause_sync();
                return (Vec::new(), false);
            }
            self.link.unsaved = true;
        }
        for change in work.changes {
            if self.save_failed {
                break;
            }
            let id = &change.id;
            match change.to {
                To::Remove => {
                    if let Some(i) = self.docs.iter().position(|d| d.id == *id) {
                        self.remove_doc(i, tx);
                    }
                }
                To::Take(there) => self.take(id, there),
                To::KeepBoth(there) => {
                    if let Some(d) = self.docs.iter().find(|d| d.id == *id) {
                        let (title, sheet) = (copy_title(&d.title), d.sheet.clone());
                        self.add_doc(&title, sheet);
                        // Never overwrite the original until the local copy
                        // can be reopened by its new id after a restart.
                        if !store::save(&mut self.prefs, &self.docs[0])
                            || !store::save_ids(&mut self.prefs, &self.docs)
                        {
                            let copy = self.docs.remove(0);
                            self.open -= 1;
                            store::remove(&mut self.prefs, &copy.id);
                            self.save_failed = true;
                            break;
                        }
                    }
                    self.take(id, there);
                }
            }
            done.push((change.id, change.incoming));
        }
        if !done.is_empty() {
            let open = self.doc().id.clone();
            (self.docs).sort_by_key(|d| std::cmp::Reverse(d.modified));
            self.open = self.docs.iter().position(|d| d.id == open).unwrap_or(0);
            if !self.save_failed {
                self.save_failed = !store::save_ids(&mut self.prefs, &self.docs);
            }
            tx.instant();
        }
        let mut synced = work.synced;
        for (id, hash) in &done {
            match hash {
                Some(h) => synced.insert(id.clone(), *h),
                None => synced.remove(id),
            };
        }
        self.link.trouble = work.trouble;
        if self.save_failed && !done.is_empty() {
            // Autosave must commit these incoming edits before their history.
            self.link.synced = synced;
            self.link.unsaved = true;
        } else {
            self.save_synced(synced);
        }
        if self.save_failed && total > 0 {
            self.pause_sync();
            return (Vec::new(), false);
        }
        // A deferred change retries on SETTLE. Sending the same snapshot here would
        // immediately wake the worker again for as long as the person keeps typing.
        if !done.is_empty() {
            self.tables_saved();
        }
        let all = done.len() == total;
        (done, all)
    }

    pub fn place(&self) -> String {
        (self.link.dir.as_deref()).map_or_else(|| "On My Mac".into(), place)
    }

    pub fn place_menu(&self) -> PopupMenu {
        let here = self.link.dir.as_deref();
        let within = |root: &Path| here.is_some_and(|dir| dir.starts_with(root));
        let drives = drives();
        let mut menu = PopupMenu::new()
            .item(PopupItem::new("local", "On My Mac").checked(here.is_none()))
            .separator();
        for (name, root) in &drives {
            let id = format!("drive:{}", root.display());
            menu = menu.item(PopupItem::new(id, name).checked(within(root)));
        }
        if let Some(dir) = here.filter(|_| !drives.iter().any(|(_, root)| within(root))) {
            menu = menu.item(PopupItem::new("same", place(dir)).checked(true));
        }
        menu = menu.item(PopupItem::new("folder", "Choose Folder…"));
        if here.is_some() {
            menu = menu
                .separator()
                .item(PopupItem::new("show-folder", "Show Folder"));
        }
        menu
    }

    pub fn pick_place(&mut self, id: &str, tx: &mut Tx) {
        self.settle(tx);
        if id != "show-folder" {
            self.link.picker += 1;
            if id != "folder" {
                self.link.choice = self.link.picker;
            }
        }
        match id {
            "local" => self.keep_in(None),
            "folder" => {
                let options = rune::FileDialogOptions {
                    title: "Keep tables in a folder".into(),
                    confirm_label: Some("Keep Tables Here".into()),
                    ..Default::default()
                };
                let picker = self.link.picker;
                tx.open_folder(options, move |s: &mut Self, picked, _| {
                    if s.link.picker == picker
                        && let Ok(Some(dir)) = picked
                    {
                        s.link.choice = picker;
                        s.choose(dir);
                    }
                });
            }
            "show-folder" => {
                if let Some(dir) = &self.link.dir {
                    let opener = if cfg!(target_os = "macos") {
                        "open"
                    } else {
                        "xdg-open"
                    };
                    std::process::Command::new(opener).arg(dir).spawn().ok();
                }
            }
            _ => {
                if let Some(root) = id.strip_prefix("drive:").map(PathBuf::from)
                    && !(self.link.dir.as_ref()).is_some_and(|dir| dir.starts_with(&root))
                {
                    self.choose(root);
                }
            }
        }
    }

    fn choose(&self, dir: PathBuf) {
        if let Some(worker) = &self.link.worker {
            worker.send(Msg::Choose(dir, self.link.choice)).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use rune::prefs::Prefs;

    use super::*;
    use crate::engine::{Pos, Sheet};
    use crate::store::Doc;

    /// One computer: its app and its worker, run by hand.
    struct Mac {
        app: App,
        syncer: Syncer,
        tx: Tx,
    }

    struct Shared(PathBuf);

    impl Shared {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("tables-{test}-{}", std::process::id()));
            std::fs::remove_dir_all(&dir).ok();
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn files(&self) -> Vec<String> {
            scan(&self.0).unwrap().into_keys().collect()
        }
    }

    impl Drop for Shared {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    impl Mac {
        fn new() -> Self {
            Self {
                app: App::with(Prefs::memory()),
                syncer: Syncer::default(),
                tx: Tx::default(),
            }
        }

        fn joined(shared: &Shared) -> Self {
            let mut mac = Self::new();
            mac.join(&shared.0);
            mac.sync();
            mac
        }

        fn join(&mut self, dir: &Path) {
            self.app.keep_in(Some(dir.into()));
            self.restart();
        }

        /// Loses everything the worker had in memory.
        fn restart(&mut self) {
            self.app.load_link();
            self.syncer = Syncer::new(self.app.link.synced.clone());
        }

        fn round(&mut self) {
            let snap = self.app.snapshot().unwrap();
            if let Some(work) = self.syncer.round(&snap, false) {
                let (done, _) = self.app.absorb(work, &mut self.tx);
                self.syncer.accepted(&done);
            }
        }

        fn sync(&mut self) {
            self.app.save();
            for _ in 0..4 {
                self.round();
            }
        }

        fn set(&mut self, id: &str, cell: &str) {
            let i = self.app.docs.iter().position(|d| d.id == id).unwrap();
            self.app
                .change_at(i, &mut self.tx, |s| s.enter(Pos::new(20, 0), cell));
        }

        fn doc(&self, id: &str) -> Option<&Doc> {
            self.app.docs.iter().find(|d| d.id == id)
        }

        fn cell(&self, id: &str) -> &str {
            self.doc(id).unwrap().sheet.input(Pos::new(20, 0))
        }

        fn delete(&mut self, id: &str) {
            self.app.delete_doc(id, &mut self.tx);
        }
    }

    #[test]
    fn edits_new_tables_and_deletions_travel_both_ways() {
        let shared = Shared::new("travel");
        let (mut a, mut b) = (Mac::joined(&shared), Mac::joined(&shared));
        assert_eq!((a.app.docs.len(), b.app.docs.len()), (4, 4));
        assert!(b.syncer.idle(&shared.0));

        a.set("books", "from a");
        b.set("trip", "from b");
        a.app.new_doc("Fresh", Sheet::default(), &mut a.tx);
        let fresh = a.app.doc().id.clone();
        a.sync();
        assert!(!b.syncer.idle(&shared.0));
        b.round();
        assert!(!b.syncer.idle(&shared.0), "still waiting to settle");
        b.sync();
        a.sync();
        assert_eq!((b.cell("books"), a.cell("trip")), ("from a", "from b"));
        assert_eq!(b.doc(&fresh).unwrap().title, "Fresh");

        b.delete("mortgage");
        b.sync();
        a.sync();
        assert!(a.doc("mortgage").is_none());
        assert_eq!(a.app.docs.len(), 4);
        assert_eq!(shared.files().len(), 4);
    }

    #[test]
    fn a_restart_only_accepts_the_part_of_an_incoming_batch_that_reached_disk() {
        let shared = Shared::new("partial");
        let (mut a, mut b) = (Mac::joined(&shared), Mac::joined(&shared));
        b.set("books", "new version");
        b.delete("trip");
        b.delete("mortgage");
        b.sync();
        let mut pending = a.app.link.synced.clone();
        let books = Saved::of(b.doc("books").unwrap());
        pending.insert("+books".into(), hash(&books));
        pending.insert("!trip".into(), 0);
        pending.insert("!mortgage".into(), 0);
        assert!(store::save_link(
            &mut a.app.prefs,
            Some(&shared.0),
            &pending
        ));
        a.app.take("books", books);
        a.delete("trip");
        // The process is interrupted before it applies the mortgage deletion.
        b.delete("books");
        b.app.restore("trip", &mut b.tx);
        b.sync();
        a.app = App::with(a.app.prefs);
        a.restart();
        a.sync();
        assert!(a.doc("books").is_none());
        assert!(a.doc("trip").is_some());
        assert!(a.doc("mortgage").is_none());
    }

    #[test]
    fn a_table_changed_on_both_is_kept_twice_even_after_a_restart() {
        let shared = Shared::new("both");
        let (mut a, mut b) = (Mac::joined(&shared), Mac::joined(&shared));
        a.set("trip", "a's");
        b.set("trip", "b's");
        a.sync();
        b.app.save();
        b.restart();
        b.sync();
        a.sync();
        for mac in [&a, &b] {
            assert_eq!(mac.cell("trip"), "a's");
            let copy = mac.app.docs.iter().find(|d| d.title.ends_with("(copy)"));
            assert_eq!(mac.cell(&copy.unwrap().id), "b's");
            assert_eq!(mac.app.docs.len(), 5);
        }
    }

    #[test]
    fn an_edit_outlives_a_deletion_elsewhere() {
        let shared = Shared::new("outlive");
        let (mut a, mut b) = (Mac::joined(&shared), Mac::joined(&shared));
        a.delete("trip");
        b.set("trip", "wanted");
        a.sync();
        b.sync();
        a.sync();
        assert_eq!(a.cell("trip"), "wanted");
        assert!(a.app.deleted.is_empty());

        a.set("books", "wanted");
        b.delete("books");
        a.sync();
        b.sync();
        assert_eq!(b.cell("books"), "wanted");
    }

    #[test]
    fn a_missing_or_emptied_folder_deletes_nothing() {
        let shared = Shared::new("missing");
        let mut a = Mac::joined(&shared);
        let away = shared.0.with_extension("away");
        std::fs::rename(&shared.0, &away).unwrap();
        a.set("trip", "offline");
        a.sync();
        assert_eq!(a.app.docs.len(), 4);
        assert_eq!(a.app.link.trouble.as_deref(), Some("Folder not found"));
        assert!(!shared.0.exists());

        std::fs::rename(&away, &shared.0).unwrap();
        assert!(!a.syncer.idle(&shared.0), "retry after an error");
        a.sync();
        assert_eq!(a.app.link.trouble, None);
        assert_eq!(Mac::joined(&shared).cell("trip"), "offline");

        for name in shared.files() {
            std::fs::remove_file(shared.0.join(name)).unwrap();
        }
        a.sync();
        assert_eq!((a.app.docs.len(), shared.files().len()), (4, 4));
    }

    #[test]
    fn a_second_mac_takes_the_folders_tables_without_its_own_samples() {
        let shared = Shared::new("samples");
        let mut a = Mac::joined(&shared);
        a.delete("trip");
        a.set("budget", "mine");
        a.sync();
        let mut b = Mac::new();
        b.set("books", "kept");
        b.app.save();
        b.join(&shared.0);
        b.sync();
        a.sync();
        for mac in [&a, &b] {
            assert!(mac.doc("trip").is_none());
            assert_eq!(mac.cell("budget"), "mine");
            assert_eq!(mac.app.docs.len(), 4);
        }
        let copy = a.app.docs.iter().find(|d| d.title == "Reading List (copy)");
        assert_eq!(a.cell(&copy.unwrap().id), "kept");
    }

    #[test]
    fn a_services_conflicted_copy_becomes_a_table_and_a_broken_file_is_left_alone() {
        let shared = Shared::new("stray");
        let (mut a, mut b) = (Mac::joined(&shared), Mac::joined(&shared));
        std::fs::copy(
            file(&shared.0, "trip"),
            shared
                .0
                .join("trip (Adam's conflicted copy 2026-12-22).table"),
        )
        .unwrap();
        let books = file(&shared.0, "books");
        std::fs::write(&books, "{\"title\": \"Rea").unwrap();
        std::fs::write(shared.0.join("notes.json"), "{}").unwrap();
        a.set("books", "newer");
        a.sync();
        b.sync();
        for mac in [&a, &b] {
            let copies = (mac.app.docs.iter()).filter(|d| d.title == "Lisbon in April (copy)");
            assert_eq!(copies.count(), 1);
            assert_eq!(mac.app.docs.len(), 5);
            assert!(mac.app.link.trouble.is_some());
        }
        assert!(std::fs::read_to_string(&books).unwrap().ends_with("Rea"));
        assert!(shared.0.join("notes.json").exists());
    }

    #[test]
    fn conflicting_names_never_discard_a_different_table() {
        let shared = Shared::new("same-name");
        let mut a = Mac::joined(&shared);
        for (name, id) in [
            ("trip-copy", "trip"),
            ("trip copy", "books"),
            ("trip (copy)", "budget"),
        ] {
            std::fs::copy(file(&shared.0, id), file(&shared.0, name)).unwrap();
        }
        a.sync();
        // A restart after publishing the copy, before removing its source.
        std::fs::copy(file(&shared.0, "books"), file(&shared.0, "trip copy")).unwrap();
        a.restart();
        a.sync();
        let b = Mac::joined(&shared);
        for mac in [&a, &b] {
            assert_eq!(mac.doc("trip-copy").unwrap().title, "Lisbon in April");
            for title in ["Reading List (copy)", "Monthly Budget (copy)"] {
                assert_eq!(mac.app.docs.iter().filter(|d| d.title == title).count(), 1);
            }
            assert_eq!(mac.app.docs.len(), 7);
        }
        assert_eq!(shared.files().len(), 7);
    }

    #[test]
    fn a_change_waits_for_edits_not_yet_saved_and_never_closes_a_cell() {
        let shared = Shared::new("typing");
        let (mut a, mut b) = (Mac::joined(&shared), Mac::joined(&shared));
        let open = b.app.doc().id.clone();
        b.app
            .begin_edit(crate::edit::Place::Cell, Some("half"), &mut b.tx);
        a.set(&open, "from a");
        a.sync();
        b.sync();
        assert_eq!(b.cell(&open), "from a");
        assert!(b.app.editing.is_some());
        assert_eq!(b.app.input.text, "half");

        a.delete(&open);
        a.sync();
        b.sync();
        assert!(b.app.editing.is_some());
        b.app.commit(&mut b.tx);
        b.sync();
        a.sync();
        assert_eq!(a.cell(&open), "from a");
    }

    #[test]
    fn a_deferred_deletion_does_not_wake_the_worker_immediately() {
        let shared = Shared::new("defer");
        let (mut a, mut b) = (Mac::joined(&shared), Mac::joined(&shared));
        let open = b.app.doc().id.clone();
        b.app
            .begin_edit(crate::edit::Place::Cell, Some("mine"), &mut b.tx);
        a.delete(&open);
        a.sync();
        let (send, inbox) = channel();
        b.app.link.worker = Some(send);
        b.round();
        b.round();
        assert!(inbox.try_recv().is_err());
        assert!(b.doc(&open).is_some());
        b.app.cancel_edit(&mut b.tx);
        b.round();
        assert!(b.doc(&open).is_none());
        assert!(matches!(inbox.try_recv(), Ok(Msg::Saved(Some(_)))));
    }

    #[test]
    fn picking_a_drive_makes_a_folder_and_picking_that_folder_reuses_it() {
        let shared = Shared::new("pick");
        let dir = settle_on(&shared.0).unwrap();
        assert_eq!(dir, shared.0.join("Tables"));
        assert_eq!(settle_on(&shared.0).unwrap(), dir);
        assert_eq!(settle_on(&dir).unwrap(), dir);
        assert!(settle_on(&shared.0.join("gone")).is_err());
        let at = |p: &str| place(Path::new(p));
        assert_eq!(
            at("/Users/t/Library/CloudStorage/GoogleDrive-t@x.com/My Drive/Tables"),
            "Google Drive"
        );
        assert_eq!(
            at("/Users/t/Library/Mobile Documents/com~apple~CloudDocs/Tables"),
            "iCloud Drive"
        );
        assert_eq!(at("/Users/t/Dropbox (Work)/Tables"), "Dropbox (Work)");
    }
}
