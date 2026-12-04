//! Command palette state and the local fuzzy matcher.

use rune::{Icon, TextEdit};

use crate::model::NoteId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    OpenNote(NoteId),
    NewNote,
    ToggleMode,
    ToggleSidebar,
    ToggleTheme,
    DailyNote,
    ExportNote,
    RevealVault,
    RevealTrash,
    SwitchVault,
    About,
}

#[derive(Clone)]
pub struct PaletteItem {
    pub label: String,
    pub detail: String,
    pub shortcut: String,
    pub icon: &'static Icon,
    pub action: PaletteAction,
}

pub struct PaletteState {
    pub open: bool,
    pub query: TextEdit,
    pub selected: usize,
    pub items: Vec<PaletteItem>,
    pub filtered: Vec<usize>,
}

impl Default for PaletteState {
    fn default() -> Self {
        Self {
            open: false,
            query: TextEdit::new(""),
            selected: 0,
            items: Vec::new(),
            filtered: Vec::new(),
        }
    }
}

impl PaletteState {
    pub fn open(&mut self, notes: &[(NoteId, String, String)]) {
        self.open = true;
        self.query = TextEdit::new("");
        self.selected = 0;
        self.items.clear();

        for (id, title, path) in notes {
            self.items.push(PaletteItem {
                label: title.clone(),
                detail: path.clone(),
                shortcut: String::new(),
                icon: &rune_theme_opencode::icons::FILE_DOCUMENT,
                action: PaletteAction::OpenNote(id.clone()),
            });
        }

        let actions = [
            (
                "New note",
                "Create an empty Markdown note",
                crate::shortcuts::chord("N"),
                &rune_theme_opencode::icons::PLUS,
                PaletteAction::NewNote,
            ),
            (
                "Toggle Write / Canvas",
                "Switch workspace mode",
                crate::shortcuts::chord("E"),
                &rune_theme_opencode::icons::DOT_GRID,
                PaletteAction::ToggleMode,
            ),
            (
                "Toggle sidebar",
                "Show or hide the note list",
                crate::shortcuts::chord("\\"),
                &rune_theme_opencode::icons::SIDEBAR,
                PaletteAction::ToggleSidebar,
            ),
            (
                "Toggle theme",
                "Switch between light and dark",
                String::new(),
                &rune_theme_opencode::icons::SLIDERS,
                PaletteAction::ToggleTheme,
            ),
            (
                "Create daily note",
                "Open today's YYYY-MM-DD note",
                String::new(),
                &rune_theme_opencode::icons::CHECKLIST,
                PaletteAction::DailyNote,
            ),
            (
                "Export current note",
                "Copy the full Markdown to the clipboard",
                String::new(),
                &rune_theme_opencode::icons::COPY,
                PaletteAction::ExportNote,
            ),
            (
                "Reveal vault folder",
                "Show the vault in Finder or Explorer",
                String::new(),
                &rune_theme_opencode::icons::FOLDER,
                PaletteAction::RevealVault,
            ),
            (
                "Open vault trash",
                "Recover notes deleted from this vault",
                String::new(),
                &rune_theme_opencode::icons::TRASH,
                PaletteAction::RevealTrash,
            ),
            (
                "Switch vault…",
                "Open another folder of Markdown notes",
                String::new(),
                &rune_theme_opencode::icons::FOLDER_ADD_LEFT,
                PaletteAction::SwitchVault,
            ),
            (
                "About Rune Notes",
                "Version, license and build information",
                String::new(),
                &rune_theme_opencode::icons::HELP,
                PaletteAction::About,
            ),
        ];
        for (label, detail, shortcut, icon, action) in actions {
            self.items.push(PaletteItem {
                label: label.to_owned(),
                detail: detail.to_owned(),
                shortcut: shortcut.to_owned(),
                icon,
                action,
            });
        }
        self.rebuild();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query = TextEdit::new("");
        self.selected = 0;
        self.filtered.clear();
    }

    pub fn rebuild(&mut self) {
        let query = self.query.text.trim().to_lowercase();
        let mut scored: Vec<(usize, i32)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                score(&query, &item.label)
                    .or_else(|| score(&query, &item.detail).map(|s| s - 40))
                    .map(|s| (i, s))
            })
            .collect();
        scored.sort_by_key(|(i, score)| (std::cmp::Reverse(*score), *i));
        self.filtered = scored.into_iter().map(|(i, _)| i).take(80).collect();
        if self.filtered.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.filtered.len() {
            self.selected = self.filtered.len() - 1;
        }
    }

    pub fn move_selection(&mut self, delta: i32) {
        if self.filtered.is_empty() {
            self.selected = 0;
            return;
        }
        let len = self.filtered.len() as i32;
        let next = (self.selected as i32 + delta).rem_euclid(len);
        self.selected = next as usize;
    }

    pub fn selected_action(&self) -> Option<PaletteAction> {
        let index = *self.filtered.get(self.selected)?;
        self.items.get(index).map(|item| item.action.clone())
    }

    pub fn visible(&self) -> impl Iterator<Item = &PaletteItem> {
        self.filtered
            .iter()
            .filter_map(|index| self.items.get(*index))
    }
}

pub fn score(query: &str, text: &str) -> Option<i32> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    let hay = text.to_lowercase();
    if hay == query {
        return Some(2000);
    }
    if hay.starts_with(&query) {
        return Some(1600 - hay.len().min(200) as i32);
    }
    if let Some(at) = hay.find(&query) {
        return Some(1200 - at.min(200) as i32);
    }
    let mut needle = query.chars().peekable();
    let mut score = 300i32;
    let mut last_match = None;
    let mut first = true;
    for (index, ch) in hay.chars().enumerate() {
        if needle.peek().is_some_and(|n| *n == ch) {
            needle.next();
            if first {
                score += 60;
                first = false;
            }
            if last_match.is_some_and(|last| index == last + 1) {
                score += 15;
            }
            if index == 0
                || !hay
                    .chars()
                    .nth(index.saturating_sub(1))
                    .is_some_and(|c| c.is_alphanumeric())
            {
                score += 20;
            }
            last_match = Some(index);
        }
    }
    needle.peek().is_none().then_some(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_beats_subsequence() {
        assert!(score("can", "Canvas") > score("can", "Command palette: new note"));
    }

    #[test]
    fn subsequence_matches_in_order() {
        assert!(score("kbs", "Keyboard shortcuts").is_some());
        assert!(score("zzz", "Keyboard shortcuts").is_none());
    }
}
