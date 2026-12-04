//! Vault loading, atomic Markdown persistence, spatial sidecar, search index and watcher.

mod atomic;
mod index;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

use crate::markdown;
use crate::model::{CanvasDocument, CanvasNode, Note, NoteId};

pub use atomic::atomic_write;
pub use index::{SearchHit, SearchIndex};

const STARTER_MARKER: &str = ".rune-notes-initialized";
pub const CANVAS_FILE: &str = ".canvas.json";

pub struct Vault {
    pub root: PathBuf,
    pub notes: BTreeMap<NoteId, Note>,
    pub canvas: CanvasDocument,
    pub index: SearchIndex,
    /// Notes with edits newer than what is on disk.
    pub dirty: BTreeMap<NoteId, Instant>,
    pub last_edit: Option<Instant>,
    pub canvas_dirty: Option<Instant>,
    pub last_error: Option<String>,
    watcher: Option<RecommendedWatcher>,
    watch_rx: Option<mpsc::Receiver<notify::Result<notify::Event>>>,
    ignore_until: HashMap<PathBuf, Instant>,
}

impl Vault {
    pub fn open(path: &Path) -> io::Result<Vault> {
        fs::create_dir_all(path)?;
        let root = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        ensure_starter_notes(&root)?;

        let notes = load_notes(&root);
        let mut canvas = load_canvas(&root).unwrap_or_default();
        let mut changed_canvas = false;
        for (index, id) in notes.keys().enumerate() {
            if !canvas.nodes.contains_key(id.as_str()) {
                canvas
                    .nodes
                    .insert(id.as_str().to_owned(), default_node(index));
                changed_canvas = true;
            }
        }
        let index = SearchIndex::build(&notes);

        let mut vault = Vault {
            root,
            notes,
            canvas,
            index,
            dirty: BTreeMap::new(),
            last_edit: None,
            canvas_dirty: None,
            last_error: None,
            watcher: None,
            watch_rx: None,
            ignore_until: HashMap::new(),
        };
        if changed_canvas {
            vault.save_canvas();
        }
        Ok(vault)
    }

    pub fn start_watcher(&mut self, wake: rune::Waker) {
        if self.watcher.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let waker = wake.clone();
        let result = notify::recommended_watcher(move |event| {
            let _ = tx.send(event);
            waker();
        });
        let mut watcher = match result {
            Ok(watcher) => watcher,
            Err(error) => {
                self.last_error = Some(format!("File watcher: {error}"));
                return;
            }
        };
        if let Err(error) = watcher.watch(&self.root, RecursiveMode::Recursive) {
            self.last_error = Some(format!("File watcher: {error}"));
            return;
        }
        self.watcher = Some(watcher);
        self.watch_rx = Some(rx);
    }

    pub fn note(&self, id: &NoteId) -> Option<&Note> {
        self.notes.get(id)
    }

    pub fn sorted_ids(&self) -> Vec<NoteId> {
        let mut ids: Vec<NoteId> = self.notes.keys().cloned().collect();
        ids.sort_by(|a, b| {
            let pa = self
                .canvas
                .nodes
                .get(a.as_str())
                .map(|n| n.pinned)
                .unwrap_or(false);
            let pb = self
                .canvas
                .nodes
                .get(b.as_str())
                .map(|n| n.pinned)
                .unwrap_or(false);
            pb.cmp(&pa).then_with(|| {
                let ma = self
                    .notes
                    .get(a)
                    .map(|n| n.modified)
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                let mb = self
                    .notes
                    .get(b)
                    .map(|n| n.modified)
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                mb.cmp(&ma)
            })
        });
        ids
    }

    pub fn default_active(&self, last: Option<&str>) -> Option<NoteId> {
        if last.is_none() {
            let inbox = NoteId::new("inbox");
            if self.notes.contains_key(&inbox) {
                return Some(inbox);
            }
        }
        if let Some(last) = last {
            let id = NoteId::new(last);
            if self.notes.contains_key(&id) {
                return Some(id);
            }
        }
        self.sorted_ids().into_iter().next()
    }

    pub fn node(&self, id: &NoteId) -> Option<&CanvasNode> {
        self.canvas.nodes.get(id.as_str())
    }

    pub fn node_mut(&mut self, id: &NoteId) -> Option<&mut CanvasNode> {
        self.canvas.nodes.get_mut(id.as_str())
    }

    pub fn ensure_node(&mut self, id: &NoteId, position: Option<(f32, f32)>) -> CanvasNode {
        if let Some(node) = self.canvas.nodes.get(id.as_str()) {
            return *node;
        }
        let (x, y) = position.unwrap_or_else(|| self.next_position());
        let node = CanvasNode {
            x,
            y,
            ..CanvasNode::default()
        };
        self.canvas.nodes.insert(id.as_str().to_owned(), node);
        self.canvas_dirty = Some(Instant::now());
        node
    }

    pub fn next_position(&self) -> (f32, f32) {
        let n = self.notes.len().max(self.canvas.nodes.len());
        let col = (n % 3) as f32;
        let row = (n / 3) as f32;
        (96.0 + col * 360.0, 96.0 + row * 300.0)
    }

    /// Apply a body whose Markdown analysis the caller already computed.
    pub fn update_body_info(&mut self, id: &NoteId, body: String, info: &markdown::MarkdownInfo) {
        let Some(note) = self.notes.get_mut(id) else {
            return;
        };
        if note.body == body {
            return;
        }
        note.body = body;
        note.title = info.title.clone();
        note.preview = info.preview.clone();
        note.links = info.links.clone();
        note.words = info.words;
        note.chars = info.chars;
        note.revision = note.revision.wrapping_add(1);
        let snapshot = note.clone();
        self.index.upsert(&snapshot);
        self.dirty.insert(id.clone(), Instant::now());
        self.last_edit = Some(Instant::now());
    }

    pub fn save_note(&mut self, id: &NoteId) -> bool {
        let Some(note) = self.notes.get(id) else {
            return false;
        };
        let path = note.path.clone();
        let body = note.body.clone();
        self.ignore_until
            .insert(path.clone(), Instant::now() + Duration::from_secs(2));
        match atomic_write(&path, body.as_bytes()) {
            Ok(()) => {
                if let Some(note) = self.notes.get_mut(id) {
                    note.modified = SystemTime::now();
                }
                self.dirty.remove(id);
                self.last_error = None;
                true
            }
            Err(error) => {
                self.last_error = Some(format!("{}: {error}", path.display()));
                self.dirty.insert(id.clone(), Instant::now());
                false
            }
        }
    }

    /// Save every due note and the canvas. Returns true when anything was written.
    pub fn save_due(&mut self) -> bool {
        let now = Instant::now();
        let due: Vec<NoteId> = self
            .dirty
            .iter()
            .filter(|(_, at)| now.duration_since(**at) >= Duration::from_millis(300))
            .map(|(id, _)| id.clone())
            .collect();
        let mut wrote = false;
        for id in due {
            wrote |= self.save_note(&id);
        }
        if self
            .canvas_dirty
            .map(|at| now.duration_since(at) >= Duration::from_millis(150))
            .unwrap_or(false)
        {
            wrote |= self.save_canvas();
        }
        if wrote {
            self.last_edit = Some(now);
        }
        wrote
    }

    pub fn flush_all(&mut self) {
        let ids: Vec<NoteId> = self.dirty.keys().cloned().collect();
        for id in ids {
            self.save_note(&id);
        }
        if self.canvas_dirty.is_some() {
            self.save_canvas();
        }
    }

    pub fn save_canvas(&mut self) -> bool {
        let path = self.root.join(CANVAS_FILE);
        let Ok(text) = serde_json::to_string_pretty(&self.canvas) else {
            return false;
        };
        self.ignore_until
            .insert(path.clone(), Instant::now() + Duration::from_secs(2));
        match atomic_write(&path, text.as_bytes()) {
            Ok(()) => {
                self.canvas_dirty = None;
                true
            }
            Err(error) => {
                self.last_error = Some(format!("{}: {error}", path.display()));
                false
            }
        }
    }

    pub fn mark_canvas_dirty(&mut self) {
        self.canvas_dirty = Some(Instant::now());
    }

    pub fn create_note(&mut self, title: &str, position: Option<(f32, f32)>) -> io::Result<NoteId> {
        let title = sanitize_title(title);
        let slug = self.unique_slug(&title);
        let id = NoteId::new(&slug);
        let path = self.root.join(name_for_slug(&slug));
        let body = format!("# {title}\n\n");
        atomic_write(&path, body.as_bytes())?;
        self.ignore_until
            .insert(path.clone(), Instant::now() + Duration::from_secs(2));
        let note = Note::parse(id.clone(), path, body, SystemTime::now());
        self.index.upsert(&note);
        self.notes.insert(id.clone(), note);
        self.ensure_node(&id, position);
        self.canvas_dirty = Some(Instant::now());
        Ok(id)
    }

    pub fn create_daily(&mut self, date: &str) -> io::Result<NoteId> {
        let id = NoteId::new(slugify(date));
        if self.notes.contains_key(&id) {
            return Ok(id);
        }
        let position = self.next_position();
        let path = self.root.join(name_for_slug(&slugify(date)));
        let body = format!("# {date}\n\n");
        atomic_write(&path, body.as_bytes())?;
        self.ignore_until
            .insert(path.clone(), Instant::now() + Duration::from_secs(2));
        let note = Note::parse(id.clone(), path, body, SystemTime::now());
        self.index.upsert(&note);
        self.notes.insert(id.clone(), note);
        self.ensure_node(&id, Some(position));
        self.canvas_dirty = Some(Instant::now());
        Ok(id)
    }

    pub fn delete_note(&mut self, id: &NoteId) -> io::Result<()> {
        let Some(note) = self.notes.get(id).cloned() else {
            return Ok(());
        };
        // Local recoverable deletion: move the file into the vault's hidden trash.
        if note.path.exists() {
            let trash = self.root.join(".trash");
            fs::create_dir_all(&trash)?;
            let stamp = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let name = note
                .path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("{}.md", id.as_str().replace('/', "-")));
            let mut destination = trash.join(format!("{stamp}-{name}"));
            let mut suffix = 1;
            while destination.exists() {
                destination = trash.join(format!("{stamp}-{suffix}-{name}"));
                suffix += 1;
            }
            self.ignore_until
                .insert(note.path.clone(), Instant::now() + Duration::from_secs(2));
            fs::rename(&note.path, destination)?;
        }
        self.notes.remove(id);
        self.index.remove(id);
        self.dirty.remove(id);
        self.canvas.nodes.remove(id.as_str());
        self.canvas_dirty = Some(Instant::now());
        Ok(())
    }

    pub fn rename_note(&mut self, id: &NoteId, new_title: &str) -> io::Result<NoteId> {
        let Some(old) = self.notes.get(id).cloned() else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "note not found"));
        };
        let new_title = sanitize_title(new_title);
        let old_title = old.title.clone();
        let old_stem = id.file_name().to_owned();
        let new_slug = self.unique_slug_excluding(&new_title, id);
        let new_id = NoteId::new(&new_slug);
        let new_path = self.root.join(name_for_slug(&new_slug));
        let mut body = markdown::replace_first_h1(&old.body, &new_title);

        if new_id != *id {
            // Rewrite links in every note before moving files.
            let old_names = [old_title.as_str(), old_stem.as_str()];
            for (other_id, other) in self.notes.iter_mut() {
                if *other_id == *id {
                    continue;
                }
                let rewritten = markdown::rewrite_wikilinks(&other.body, &old_names, &new_title);
                if rewritten != other.body {
                    other.body = rewritten;
                    other.refresh();
                    let path = other.path.clone();
                    let content = other.body.clone();
                    self.ignore_until
                        .insert(path.clone(), Instant::now() + Duration::from_secs(2));
                    atomic_write(&path, content.as_bytes())?;
                    other.modified = SystemTime::now();
                }
            }
            body = markdown::rewrite_wikilinks(&body, &old_names, &new_title);
        }

        self.ignore_until
            .insert(old.path.clone(), Instant::now() + Duration::from_secs(2));
        self.ignore_until
            .insert(new_path.clone(), Instant::now() + Duration::from_secs(2));
        atomic_write(&new_path, body.as_bytes())?;
        if new_path != old.path {
            let _ = fs::remove_file(&old.path);
        }

        self.notes.remove(id);
        self.index.remove(id);
        self.dirty.remove(id);
        let note = Note::parse(new_id.clone(), new_path, body, SystemTime::now());
        self.index.upsert(&note);
        self.notes.insert(new_id.clone(), note);

        if let Some(node) = self.canvas.nodes.remove(id.as_str()) {
            self.canvas.nodes.insert(new_id.as_str().to_owned(), node);
            self.canvas_dirty = Some(Instant::now());
        }
        self.rebuild_index();
        Ok(new_id)
    }

    fn rebuild_index(&mut self) {
        self.index = SearchIndex::build(&self.notes);
    }

    pub fn resolve_link(&self, target: &str) -> Option<NoteId> {
        let target = target.split('#').next().unwrap_or(target).trim();
        if target.is_empty() {
            return None;
        }
        let lower = target.to_lowercase();
        for (id, note) in &self.notes {
            if note.title.eq_ignore_ascii_case(target)
                || id.file_name().eq_ignore_ascii_case(target)
            {
                return Some(id.clone());
            }
        }
        for (id, note) in &self.notes {
            if note.title.to_lowercase().contains(&lower)
                || id.as_str().to_lowercase().contains(&lower)
            {
                return Some(id.clone());
            }
        }
        None
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        self.index.search(query, limit)
    }

    pub fn search_notes(&self, query: &str, limit: usize) -> Vec<NoteId> {
        if query.trim().is_empty() {
            return self.sorted_ids().into_iter().take(limit).collect();
        }
        self.search(query, limit)
            .into_iter()
            .map(|hit| hit.id)
            .collect()
    }

    pub fn note_links(&self) -> Vec<(NoteId, NoteId)> {
        // One title/stem map for the whole graph instead of a full vault scan per link.
        let mut targets: HashMap<String, NoteId> = HashMap::with_capacity(self.notes.len() * 2);
        for (id, note) in &self.notes {
            targets
                .entry(note.title.to_lowercase())
                .or_insert_with(|| id.clone());
            targets
                .entry(id.file_name().to_lowercase())
                .or_insert_with(|| id.clone());
            targets
                .entry(id.as_str().to_lowercase())
                .or_insert_with(|| id.clone());
        }
        let mut edges = Vec::new();
        for (id, note) in &self.notes {
            for link in &note.links {
                let target = link.target.split('#').next().unwrap_or(&link.target).trim();
                if target.is_empty() {
                    continue;
                }
                if let Some(target_id) = targets.get(&target.to_lowercase())
                    && target_id != id
                {
                    edges.push((id.clone(), target_id.clone()));
                }
            }
        }
        edges
    }

    pub fn poll_watch(&mut self) -> WatchOutcome {
        let Some(rx) = &self.watch_rx else {
            return WatchOutcome::default();
        };
        let mut paths = HashSet::new();
        while let Ok(result) = rx.try_recv() {
            if let Ok(event) = result {
                for path in event.paths {
                    paths.insert(path);
                }
            }
        }
        if paths.is_empty() {
            return WatchOutcome::default();
        }
        let now = Instant::now();
        self.ignore_until.retain(|_, until| *until > now);
        let mut outcome = WatchOutcome::default();

        for path in paths {
            if self
                .ignore_until
                .get(&path)
                .is_some_and(|until| *until > now)
            {
                continue;
            }
            if path.file_name().and_then(|name| name.to_str()) == Some(CANVAS_FILE) {
                if self.canvas_dirty.is_none()
                    && let Some(canvas) = load_canvas(&self.root)
                {
                    self.canvas = canvas;
                    for (index, id) in self.notes.keys().enumerate() {
                        if !self.canvas.nodes.contains_key(id.as_str()) {
                            self.canvas
                                .nodes
                                .insert(id.as_str().to_owned(), default_node(index));
                        }
                    }
                    outcome.changed = true;
                }
                continue;
            }
            if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                continue;
            }
            let Some(id) = NoteId::from_path(&self.root, &path) else {
                continue;
            };
            if path.exists() {
                let Ok(body) = fs::read_to_string(&path) else {
                    continue;
                };
                let modified = fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .unwrap_or_else(|_| SystemTime::now());
                if let Some(note) = self.notes.get(&id)
                    && (note.body == body || self.dirty.contains_key(&id))
                {
                    continue;
                }
                let note = Note::parse(id.clone(), path, body, modified);
                self.index.upsert(&note);
                self.notes.insert(id.clone(), note);
                if !self.canvas.nodes.contains_key(id.as_str()) {
                    let node = default_node(self.notes.len());
                    self.canvas.nodes.insert(id.as_str().to_owned(), node);
                    self.canvas_dirty = Some(Instant::now());
                }
                outcome.changed = true;
                outcome.changed_notes.push(id);
            } else if self.notes.contains_key(&id) {
                if self.dirty.contains_key(&id) {
                    continue;
                }
                self.notes.remove(&id);
                self.index.remove(&id);
                self.canvas.nodes.remove(id.as_str());
                self.canvas_dirty = Some(Instant::now());
                outcome.changed = true;
                outcome.removed_notes.push(id);
            }
        }
        outcome
    }
}

#[derive(Default, Debug)]
pub struct WatchOutcome {
    pub changed: bool,
    pub changed_notes: Vec<NoteId>,
    pub removed_notes: Vec<NoteId>,
}

fn load_notes(root: &Path) -> BTreeMap<NoteId, Note> {
    let mut notes = BTreeMap::new();
    walk(root, &mut |path| {
        if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
            return;
        }
        let Some(id) = NoteId::from_path(root, path) else {
            return;
        };
        let Ok(body) = fs::read_to_string(path) else {
            return;
        };
        let modified = fs::metadata(path)
            .and_then(|m| m.modified())
            .unwrap_or_else(|_| SystemTime::now());
        notes.insert(
            id.clone(),
            Note::parse(id, path.to_path_buf(), body, modified),
        );
    });
    notes
}

fn walk(dir: &Path, visit: &mut impl FnMut(&Path)) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if file_type.is_dir() {
            walk(&path, visit);
        } else {
            visit(&path);
        }
    }
}

fn load_canvas(root: &Path) -> Option<CanvasDocument> {
    let text = fs::read_to_string(root.join(CANVAS_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

fn default_node(index: usize) -> CanvasNode {
    let col = (index % 3) as f32;
    let row = (index / 3) as f32;
    CanvasNode {
        x: 96.0 + col * 360.0,
        y: 96.0 + row * 300.0,
        ..CanvasNode::default()
    }
}

fn ensure_starter_notes(root: &Path) -> io::Result<()> {
    let marker = root.join(STARTER_MARKER);
    if marker.exists() {
        return Ok(());
    }
    let mut has_notes = false;
    walk(root, &mut |path| {
        if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            has_notes = true;
        }
    });
    if !has_notes {
        atomic_write(&root.join("inbox.md"), INBOX.as_bytes())?;
        atomic_write(&root.join("keyboard-shortcuts.md"), SHORTCUTS.as_bytes())?;
    }
    atomic_write(&marker, b"1\n")?;
    Ok(())
}

fn sanitize_title(title: &str) -> String {
    let title = title
        .lines()
        .next()
        .unwrap_or("Untitled")
        .trim()
        .trim_matches('#')
        .trim();
    let title: String = title.chars().filter(|c| !c.is_control()).take(80).collect();
    if title.is_empty() {
        "Untitled".to_string()
    } else {
        title
    }
}

fn slugify(title: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in title.chars().flat_map(char::to_lowercase) {
        if ch.is_alphanumeric() {
            out.push(ch);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "untitled".to_string()
    } else {
        out
    }
}

fn name_for_slug(slug: &str) -> String {
    format!("{slug}.md")
}

impl Vault {
    fn unique_slug(&self, title: &str) -> String {
        self.unique_slug_excluding(title, &NoteId::new("__none__"))
    }

    fn unique_slug_excluding(&self, title: &str, except: &NoteId) -> String {
        let base = slugify(title);
        let mut candidate = base.clone();
        let mut n = 2;
        loop {
            let id = NoteId::new(&candidate);
            if id == *except || !self.notes.contains_key(&id) {
                return candidate;
            }
            candidate = format!("{base}-{n}");
            n += 1;
        }
    }
}

const INBOX: &str = r#"# Inbox

Capture first, organize later. Every note here is a plain Markdown file in the vault.

- [ ] Read [[keyboard-shortcuts]] once, then close it
- [ ] Write the first note you actually need
- [ ] Open the canvas with `Cmd/Ctrl E` and arrange two cards

> The vault is portable. Back it up like any folder, read it in any editor, and keep it for years.
"#;

const SHORTCUTS: &str = r#"# Keyboard shortcuts

| Action | Shortcut |
|---|---|
| New note | `Cmd/Ctrl N` |
| Command palette | `Cmd/Ctrl K` |
| Toggle Write / Canvas | `Cmd/Ctrl E` |
| Toggle sidebar | `Cmd/Ctrl \` |
| Focus search | `Cmd/Ctrl F` or `/` |
| Save now | `Cmd/Ctrl S` |
| Toggle rendered preview | `Cmd/Ctrl Shift P` |
| Canvas: fit all cards | `Cmd/Ctrl 1` |
| Canvas: reset to 100% | `Cmd/Ctrl 0` |
| Canvas: zoom in / out | `Cmd/Ctrl +` / `Cmd/Ctrl -` |
| Close popup, editor or selection | `Esc` |

## Canvas

- Pan with a middle-mouse drag, `Space` + left drag, or a trackpad scroll.
- Zoom around the pointer with `Cmd/Ctrl` + scroll or a pinch.
- Drag a card by its header. Hold `Shift` to snap to the 16-point grid.
- Resize from the bottom-right handle.
- Double-click a card body to edit it inline; `Esc` returns to navigation.
- Press the focus icon on a card to open it in the writer.

## Links

This note is reachable from [[inbox]]. Type `[[` in any note to link another note or create one on the spot.
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rune-notes-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn creates_starter_notes_and_sidecar() {
        let dir = temp_vault("starter");
        let mut vault = Vault::open(&dir).unwrap();
        assert!(vault.notes.contains_key(&NoteId::new("inbox")));
        assert!(vault.notes.contains_key(&NoteId::new("keyboard-shortcuts")));
        assert!(vault.node(&NoteId::new("inbox")).is_some());
        let id = vault.create_note("Daily note", None).unwrap();
        let body = "# Daily note\n\nHello";
        let info = markdown::inspect(body, &id.fallback_title());
        vault.update_body_info(&id, body.to_string(), &info);
        vault.save_note(&id);
        vault.save_canvas();
        assert!(vault.root.join("daily-note.md").exists());
        assert!(vault.root.join(CANVAS_FILE).exists());
        let reopened = Vault::open(&dir).unwrap();
        assert_eq!(reopened.note(&id).unwrap().body, "# Daily note\n\nHello");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_a_note_moves_it_to_local_trash() {
        let dir = temp_vault("trash");
        let mut vault = Vault::open(&dir).unwrap();
        let id = vault.create_note("Disposable", None).unwrap();
        let path = vault.note(&id).unwrap().path.clone();
        vault.delete_note(&id).unwrap();
        assert!(!vault.notes.contains_key(&id));
        assert!(!path.exists());
        let trash = dir.join(".trash");
        assert!(trash.is_dir());
        assert!(
            fs::read_dir(&trash).unwrap().flatten().any(|entry| entry
                .path()
                .extension()
                .and_then(|e| e.to_str())
                == Some("md"))
        );
        let reopened = Vault::open(&dir).unwrap();
        assert!(!reopened.notes.contains_key(&id));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn vault_scan_ignores_symlinked_directories() {
        let dir = temp_vault("symlink");
        let outside = temp_vault("symlink-outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("outside.md"), "# Outside\n").unwrap();
        fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("linked")).unwrap();
        let vault = Vault::open(&dir).unwrap();
        assert!(!vault.notes.contains_key(&NoteId::new("linked/outside")));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn renames_files_and_rewrites_links() {
        let dir = temp_vault("rename");
        let mut vault = Vault::open(&dir).unwrap();
        let old = NoteId::new("inbox");
        let new = vault.rename_note(&old, "Capture").unwrap();
        assert_eq!(new.as_str(), "capture");
        let shortcuts = vault.note(&NoteId::new("keyboard-shortcuts")).unwrap();
        assert!(shortcuts.body.contains("[[Capture]]"));
        assert!(!vault.root.join("inbox.md").exists());
        assert!(vault.root.join("capture.md").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
