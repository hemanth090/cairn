//! Data model shared by storage, the editor, the canvas and the command palette.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::markdown;

/// Identifies a note by its vault-relative path without the `.md` suffix.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NoteId(pub String);

impl NoteId {
    pub fn new(relative: impl Into<String>) -> Self {
        let mut s = relative.into();
        if let Some(stripped) = s.strip_suffix(".md") {
            s = stripped.to_owned();
        }
        NoteId(s)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    pub fn from_path(root: &Path, path: &Path) -> Option<Self> {
        let rel = path.strip_prefix(root).ok()?;
        let mut id = String::new();
        for component in rel.components() {
            if !id.is_empty() {
                id.push('/');
            }
            id.push_str(&component.as_os_str().to_string_lossy());
        }
        Some(NoteId::new(id))
    }

    pub fn fallback_title(&self) -> String {
        humanize_stem(self.file_name())
    }
}

impl std::fmt::Display for NoteId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A Markdown note and the cheap derived fields the UI needs every frame.
#[derive(Clone, Debug)]
pub struct Note {
    pub id: NoteId,
    pub path: PathBuf,
    pub body: String,
    pub title: String,
    pub preview: String,
    pub links: Vec<WikiLink>,
    pub modified: SystemTime,
    pub words: usize,
    pub chars: usize,
    /// Bumped whenever the parsed body changes; used by canvas memoization.
    pub revision: u64,
}

impl Note {
    pub fn parse(id: NoteId, path: PathBuf, body: String, modified: SystemTime) -> Note {
        let info = markdown::inspect(&body, &id.fallback_title());
        Note {
            id,
            path,
            body,
            title: info.title,
            preview: info.preview,
            links: info.links,
            modified,
            words: info.words,
            chars: info.chars,
            revision: 1,
        }
    }

    pub fn refresh(&mut self) {
        let info = markdown::inspect(&self.body, &self.id.fallback_title());
        self.title = info.title;
        self.preview = info.preview;
        self.links = info.links;
        self.words = info.words;
        self.chars = info.chars;
        self.revision = self.revision.wrapping_add(1);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiLink {
    pub target: String,
    pub label: Option<String>,
    /// Byte range of the whole `[[target|label]]` in the note body.
    pub start: usize,
    pub end: usize,
}

/// Spatial state for one note. Persisted in `.canvas.json`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CanvasNode {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub pinned: bool,
    pub collapsed: bool,
}

impl Default for CanvasNode {
    fn default() -> Self {
        Self {
            x: 80.0,
            y: 80.0,
            width: 320.0,
            height: 240.0,
            pinned: false,
            collapsed: false,
        }
    }
}

impl CanvasNode {
    pub const MIN_WIDTH: f32 = 220.0;
    pub const MIN_HEIGHT: f32 = 120.0;
    pub const MAX_WIDTH: f32 = 900.0;
    pub const MAX_HEIGHT: f32 = 800.0;

    pub fn effective_height(&self) -> f32 {
        if self.collapsed { 42.0 } else { self.height }
    }

    pub fn clamp(&mut self) {
        self.width = self.width.clamp(Self::MIN_WIDTH, Self::MAX_WIDTH);
        self.height = self.height.clamp(Self::MIN_HEIGHT, Self::MAX_HEIGHT);
        self.x = self.x.clamp(-100_000.0, 100_000.0);
        self.y = self.y.clamp(-100_000.0, 100_000.0);
        if !self.x.is_finite() {
            self.x = 80.0;
        }
        if !self.y.is_finite() {
            self.y = 80.0;
        }
        if !self.width.is_finite() {
            self.width = 320.0;
        }
        if !self.height.is_finite() {
            self.height = 240.0;
        }
    }
}

/// Sidecar file kept beside the Markdown so the notes stay clean.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanvasDocument {
    pub version: u32,
    #[serde(default)]
    pub nodes: BTreeMap<String, CanvasNode>,
}

impl Default for CanvasDocument {
    fn default() -> Self {
        Self {
            version: 1,
            nodes: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Write,
    Canvas,
}

impl Mode {
    pub fn index(self) -> usize {
        match self {
            Mode::Write => 0,
            Mode::Canvas => 1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Write => "Write",
            Mode::Canvas => "Canvas",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SaveState {
    #[default]
    Clean,
    Saving,
    Error(String),
}

/// Persisted app preferences. Kept in the platform config directory, never in the vault.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub vault: PathBuf,
    pub dark: bool,
    pub last_note: Option<String>,
    pub mode: Mode,
    pub preview: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            vault: default_vault_path(),
            dark: true,
            last_note: None,
            mode: Mode::Write,
            preview: false,
        }
    }
}

impl AppConfig {
    pub fn resolve_vault(mut self) -> Self {
        if let Some(vault) = cli_vault().or_else(env_vault) {
            self.vault = vault;
        }
        self
    }

    pub fn load() -> Self {
        let path = config_path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default().resolve_vault();
        };
        match serde_json::from_str::<AppConfig>(&text) {
            Ok(config) => config.resolve_vault(),
            Err(_) => {
                // Never silently overwrite a config the user may want to recover.
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let backup = path.with_file_name(format!("config.corrupt-{stamp}.json"));
                let _ = std::fs::rename(&path, backup);
                Self::default().resolve_vault()
            }
        }
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = crate::storage::atomic_write(&path, text.as_bytes());
        }
    }
}

pub fn config_path() -> PathBuf {
    if let Some(dirs) = rune::dirs::AppDirs::new("com.rune.notes") {
        dirs.config().join("config.json")
    } else if let Some(home) = rune::dirs::home() {
        home.join(".config/rune-notes/config.json")
    } else {
        PathBuf::from(".rune-notes-config.json")
    }
}

pub fn default_vault_path() -> PathBuf {
    rune::dirs::home()
        .map(|home| home.join("Documents").join("RuneNotes"))
        .unwrap_or_else(|| PathBuf::from("RuneNotes"))
}

fn env_vault() -> Option<PathBuf> {
    std::env::var_os("RUNE_NOTES_VAULT")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

fn cli_vault() -> Option<PathBuf> {
    let args = rune::extra_args();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--vault" {
            return args.get(i + 1).map(PathBuf::from);
        }
        if let Some(value) = arg.strip_prefix("--vault=")
            && !value.is_empty()
        {
            return Some(PathBuf::from(value));
        }
        i += 1;
    }
    None
}

pub fn humanize_stem(stem: &str) -> String {
    let stem = stem.trim_end_matches(".md");
    let mut out = String::with_capacity(stem.len());
    let mut capitalize = true;
    for ch in stem.chars() {
        if ch == '-' || ch == '_' {
            out.push(' ');
            capitalize = true;
        } else {
            if capitalize {
                for c in ch.to_uppercase() {
                    out.push(c);
                }
                capitalize = false;
            } else {
                out.push(ch);
            }
        }
    }
    let out = out.trim().to_string();
    if out.is_empty() {
        "Untitled".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_ids_strip_extension_and_humanize() {
        let id = NoteId::new("daily/2026-12-04.md");
        assert_eq!(id.as_str(), "daily/2026-12-04");
        assert_eq!(id.file_name(), "2026-12-04");
        assert_eq!(NoteId::new("deep-work").fallback_title(), "Deep Work");
    }

    #[test]
    fn canvas_nodes_clamp_to_sane_bounds() {
        let mut node = CanvasNode {
            x: f32::NAN,
            y: 12.0,
            width: 1.0,
            height: 9999.0,
            ..CanvasNode::default()
        };
        node.clamp();
        assert_eq!(node.x, 80.0);
        assert_eq!(node.width, CanvasNode::MIN_WIDTH);
        assert_eq!(node.height, CanvasNode::MAX_HEIGHT);
    }
}
