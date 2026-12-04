//! Root workspace view, actions, key routing and persistence orchestration.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rune::{
    Color, ColorScheme, Cursor, Cx, El, Key, KeyEvent, MagnifyEvent, PointerButton, ScrollSpec,
    TextEdit, Tx, Waker, WheelEvent, col, el, icon, row, spacer, text,
};
use rune_kit::shell::SidebarToggle;
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Kit, Markdown,
    MarkdownStyle, PaneState, SegmentedControl, Sidebar, SidebarHeader, SidebarRow, SidebarSection,
    SplitView, Toolbar,
};
use rune_theme_opencode::icons;

use crate::canvas::{self, CanvasState};
use crate::editor::{self, EditorState, WikiPopup, WikiSuggestion};
use crate::markdown;
use crate::model::{AppConfig, Mode, Note, NoteId, SaveState};
use crate::palette::{PaletteAction, PaletteState};
use crate::storage::{Vault, WatchOutcome};

pub struct Workspace {
    pub vault: Option<Vault>,
    pub vault_error: Option<String>,
    pub config: AppConfig,
    pub mode: Mode,
    pub preview: bool,
    pub active: Option<NoteId>,
    pub editor: EditorState,
    pub canvas: CanvasState,
    pub palette: PaletteState,
    pub sidebar: PaneState,
    pub search: TextEdit,
    pub search_query: String,
    pub search_selected: usize,
    pub renaming: Option<NoteId>,
    pub rename_edit: TextEdit,
    pub pending_delete: Option<NoteId>,
    pub about_open: bool,
    pub vault_dialog_open: bool,
    pub vault_edit: TextEdit,
    pub toast: Option<(String, Instant)>,
    pub waker: Option<Waker>,
    pub save_timer: bool,
    pub theme_applied: bool,
}

impl Workspace {
    pub fn load() -> Workspace {
        let config = AppConfig::load();
        let mut ws = Workspace {
            vault: None,
            vault_error: None,
            mode: config.mode,
            preview: config.preview,
            config,
            active: None,
            editor: EditorState::default(),
            canvas: CanvasState::default(),
            palette: PaletteState::default(),
            sidebar: PaneState::new(272.0).range(220.0, 380.0),
            search: TextEdit::new(""),
            search_query: String::new(),
            search_selected: 0,
            renaming: None,
            rename_edit: TextEdit::new(""),
            pending_delete: None,
            about_open: false,
            vault_dialog_open: false,
            vault_edit: TextEdit::new(""),
            toast: None,
            waker: None,
            save_timer: false,
            theme_applied: false,
        };
        ws.open_vault();
        ws
    }

    fn open_vault(&mut self) {
        let path = self.config.vault.clone();
        match Vault::open(&path) {
            Ok(vault) => {
                let active = vault.default_active(self.config.last_note.as_deref());
                self.vault = Some(vault);
                self.vault_error = None;
                if let Some(id) = active {
                    self.active = Some(id.clone());
                    if let Some(note) = self.vault.as_ref().and_then(|v| v.note(&id)) {
                        self.editor.load(note, self.kit());
                    }
                }
                self.sync_canvas();
                if self.mode == Mode::Canvas {
                    if let Some(id) = &self.active {
                        self.canvas.selected = Some(id.clone());
                        self.canvas.center_pending = Some(id.clone());
                    } else {
                        self.canvas.fit_requested = true;
                    }
                }
                if let Some(waker) = &self.waker
                    && let Some(vault) = &mut self.vault
                {
                    vault.start_watcher(waker.clone());
                }
                self.config.last_note = self.active.as_ref().map(|id| id.as_str().to_owned());
                self.config.save();
            }
            Err(error) => {
                self.vault = None;
                self.vault_error = Some(format!("{}\n{error}", path.display()));
            }
        }
    }

    fn retry_vault(&mut self) {
        self.open_vault();
        if let Some(waker) = &self.waker
            && let Some(vault) = &mut self.vault
        {
            vault.start_watcher(waker.clone());
        }
    }

    fn kit(&self) -> &'static Kit {
        rune_theme_opencode::kit(self.config.dark)
    }

    fn sync_canvas(&mut self) {
        if let Some(vault) = &self.vault {
            self.canvas.sync_order(&vault.canvas.nodes);
        }
    }
}

pub fn setup(state: &mut Workspace, waker: Waker) {
    state.waker = Some(waker.clone());
    if let Some(vault) = &mut state.vault {
        vault.start_watcher(waker);
    }
}

pub fn poll(state: &mut Workspace, _now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if !state.theme_applied {
        state.theme_applied = true;
        tx.set_color_scheme(if state.config.dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        });
    }

    for event in tx.take_raw_pointer_buttons() {
        if event.button == PointerButton::Middle {
            state.canvas.middle_down = event.pressed;
        }
        if event.button == PointerButton::Primary && !event.pressed {
            state.canvas.space_held = false;
        }
    }

    let mut reload_active = false;
    let mut active_missing = false;
    if let Some(vault) = &mut state.vault {
        let outcome: WatchOutcome = vault.poll_watch();
        if outcome.changed {
            changed = true;
            if let Some(active) = &state.active {
                if outcome.changed_notes.iter().any(|id| id == active) {
                    reload_active = true;
                }
                if outcome.removed_notes.iter().any(|id| id == active) {
                    active_missing = true;
                }
            }
        }
        if vault.last_error.is_some()
            && let SaveState::Saving = state.editor.save
        {
            state.editor.save = SaveState::Error(vault.last_error.clone().unwrap_or_default());
        }
        let now = Instant::now();
        let editor_due = vault
            .last_edit
            .map(|at| now.duration_since(at) >= Duration::from_millis(300))
            .unwrap_or(false);
        let canvas_due = vault
            .canvas_dirty
            .map(|at| now.duration_since(at) >= Duration::from_millis(150))
            .unwrap_or(false);
        if editor_due || canvas_due {
            if vault.save_due() {
                changed = true;
                if state.editor.save != SaveState::Clean {
                    state.editor.save = SaveState::Clean;
                }
                state.save_timer = false;
            }
        } else if state.save_timer {
            let remaining = vault
                .last_edit
                .map(|at| Duration::from_millis(300).saturating_sub(now.duration_since(at)))
                .unwrap_or(Duration::from_millis(50));
            schedule_save(&state.waker, remaining);
        }
    }

    if reload_active
        && let (Some(active), Some(vault)) = (&state.active, &state.vault)
        && let Some(note) = vault.note(active)
    {
        state.editor.load(note, state.kit());
        state.editor.save = SaveState::Clean;
    }
    if active_missing {
        state.sync_canvas();
        state.active = state
            .vault
            .as_ref()
            .and_then(|vault| vault.sorted_ids().into_iter().next());
        if let Some(active) = state.active.clone() {
            state.canvas.selected = Some(active.clone());
            if let Some(note) = state.vault.as_ref().and_then(|v| v.note(&active)) {
                state.editor.load(note, state.kit());
            }
        } else {
            state.canvas.selected = None;
            state.editor = EditorState::default();
        }
        changed = true;
    }

    if state.canvas.viewport_measured {
        if state.canvas.fit_requested {
            if let Some(vault) = &state.vault {
                state
                    .canvas
                    .camera
                    .fit(&vault.canvas.nodes, state.canvas.viewport);
            }
            state.canvas.fit_requested = false;
            state.canvas.center_pending = None;
            changed = true;
        } else if let Some(id) = state.canvas.center_pending.take()
            && let Some(node) = state.vault.as_ref().and_then(|v| v.node(&id)).copied()
        {
            state.canvas.camera.center_on(&node, state.canvas.viewport);
            changed = true;
        }
    }

    if let Some((_, at)) = &state.toast
        && at.elapsed() >= Duration::from_secs(3)
    {
        state.toast = None;
        changed = true;
    }

    changed
}

fn schedule_save(waker: &Option<Waker>, delay: Duration) {
    let Some(waker) = waker.clone() else {
        return;
    };
    let _ = rune::task::spawn("rune-notes-save", move || {
        std::thread::sleep(delay);
        waker();
    });
}

pub fn flush_on_close(state: &mut Workspace, tx: &mut Tx) {
    state.commit_card_edit(tx);
    if let Some(vault) = &mut state.vault {
        vault.flush_all();
    }
    state.config.save();
}

pub fn view(state: &Workspace, cx: &mut Cx<Workspace>) -> El {
    let k = state.kit();
    cx.foreground(k.c.text_base);
    cx.focus_ring(2.0, 2.0, k.c.border_focus);
    cx.press_cursor(Cursor::Pointer);
    let mut layer = Vec::new();
    let body = if let Some(error) = &state.vault_error {
        error_view(state, error, k)
    } else {
        main_view(state, cx, k, &mut layer)
    };
    rune_kit::root(body, layer).on_key_preview(handle_global)
}

fn main_view(state: &Workspace, cx: &mut Cx<Workspace>, k: &Kit, layer: &mut Vec<El>) -> El {
    let toolbar = toolbar(state, cx, k);
    let sidebar = sidebar(state, k);
    let main = match state.mode {
        Mode::Write => write_main(state, cx, k, layer),
        Mode::Canvas => canvas_main(state, cx, k, layer),
    };
    build_dialogs(state, k, layer);
    SplitView::new(main)
        .toolbar(toolbar)
        .sidebar(&state.sidebar, |s: &mut Workspace| &mut s.sidebar, sidebar)
        .titlebar_inset(cx.titlebar_inset())
        .sidebar_toggle(
            SidebarToggle::new()
                .shortcut(if cfg!(target_os = "macos") {
                    "⌘\\"
                } else {
                    "Ctrl+\\"
                })
                .labels("Show notes", "Hide notes"),
        )
        .frame_inset(8.0)
        .build(k)
}

fn toolbar(state: &Workspace, cx: &Cx<Workspace>, k: &Kit) -> Toolbar {
    let band = (cx.window_size().0
        - if state.sidebar.is_open() {
            state.sidebar.width()
        } else {
            0.0
        })
    .max(1.0);
    let title_max = (2.0 * (band * 0.5 - 192.0) - 8.0).clamp(140.0, 420.0);
    let mode = SegmentedControl::new(&["Write", "Canvas"], Some(state.mode.index()))
        .icons(&[Some(&icons::EDIT), Some(&crate::icons::CANVAS)])
        .fit()
        .label("Workspace view")
        .shortcut(0, crate::shortcuts::chord("E"))
        .shortcut(1, crate::shortcuts::chord("E"))
        .on_pick(|s: &mut Workspace, index, tx| {
            s.set_mode(
                if index == 0 {
                    Mode::Write
                } else {
                    Mode::Canvas
                },
                tx,
            )
        })
        .build(k);

    let title = state
        .active
        .as_ref()
        .and_then(|id| state.vault.as_ref().and_then(|v| v.note(id)))
        .map(|note| note.title.clone())
        .unwrap_or_else(|| {
            if state.mode == Mode::Canvas {
                "Canvas".into()
            } else {
                "Rune Notes".into()
            }
        });

    let theme = if state.config.dark {
        IconButton::new(&crate::icons::SUN)
    } else {
        IconButton::new(&crate::icons::MOON)
    }
    .variant(IconButtonVariant::Ghost)
    .control_size(ControlSize::Regular)
    .label("Toggle theme")
    .help("Toggle light and dark")
    .on_press_tx(|s: &mut Workspace, tx| s.toggle_theme(tx))
    .build(k);
    let palette = IconButton::new(&icons::MAGNIFYING_GLASS_MENU)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .label("Command palette")
        .help(format!(
            "Command palette — {}",
            crate::shortcuts::chord("K")
        ))
        .on_press_tx(|s: &mut Workspace, tx| s.open_palette(tx))
        .build(k);
    Toolbar::new()
        .leading(mode)
        .center(
            row().max_w(title_max).child(
                text(title)
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base)
                    .truncate(),
            ),
        )
        .trailing(theme)
        .trailing(palette)
}

fn sidebar(state: &Workspace, k: &Kit) -> El {
    let Some(vault) = &state.vault else {
        return Sidebar::new().build(k);
    };
    let ids = state.visible_notes();
    let rows = ids
        .iter()
        .filter_map(|id| note_row(state, id, k))
        .collect::<Vec<_>>();
    let new_note = IconButton::new(&icons::PLUS)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .label("New note")
        .help(format!("New note — {}", crate::shortcuts::chord("N")))
        .on_press_tx(|s: &mut Workspace, tx| s.new_note(tx))
        .build(k);
    let header = SidebarHeader::new("Notes")
        .count(vault.notes.len())
        .action(new_note)
        .build(k);
    let search = search_field(state, k);
    let section = SidebarSection::new("All notes").count(ids.len()).rows(rows);
    let footer = row()
        .w_full()
        .gap(6.0)
        .px(8.0)
        .pb(6.0)
        .center_y()
        .child(icon(&icons::FOLDER, 14.0).color(k.c.icon_muted))
        .child(
            text(vault_folder_label(vault))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(
            IconButton::new(&icons::OPEN_FILE)
                .variant(IconButtonVariant::GhostMuted)
                .control_size(ControlSize::Small)
                .label("Reveal vault")
                .help("Reveal vault folder")
                .on_press_tx(|s: &mut Workspace, tx| s.reveal_vault(tx))
                .build(k),
        );
    Sidebar::new()
        .header(header)
        .header(search)
        .header_gap(8.0)
        .section(section)
        .footer(footer)
        .build(k)
}

fn search_field(state: &Workspace, k: &Kit) -> El {
    let input = rune::text_input(&state.search, k.ty.ui_compact)
        .key("sidebar-search")
        .label("Search notes")
        .single_line()
        .w_full()
        .color(k.c.text_base)
        .placeholder("Search notes", k.c.text_faint)
        .caret(k.c.text_accent, k.selection())
        .on_edit(|s: &mut Workspace| &mut s.search)
        .on_input_change(|s: &mut Workspace, _tx| {
            s.search_query = s.search.text.clone();
            s.search_selected = 0;
        })
        .on_input_key(|s: &mut Workspace, ev, tx| s.on_search_key(ev, tx));
    row()
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(k.radius.md)
        .fill(k.c.layer_02)
        .border(1.0, k.c.border_base)
        .child(icon(&icons::MAGNIFYING_GLASS, 14.0).color(k.c.icon_muted))
        .child(input.grow(1.0).shrink().min_w(0.0))
}

fn note_row(state: &Workspace, id: &NoteId, k: &Kit) -> Option<El> {
    let vault = state.vault.as_ref()?;
    let note = vault.note(id)?;
    let pinned = vault.node(id).map(|n| n.pinned).unwrap_or(false);
    let mut row = SidebarRow::new(note.title.clone())
        .icon(&icons::FILE_DOCUMENT)
        .subtitle(note.preview.clone())
        .detail(relative_time(note.modified))
        .selected(state.active.as_ref() == Some(id))
        .on_select({
            let id = id.clone();
            move |s: &mut Workspace, tx| s.select_note(id.clone(), tx)
        })
        .on_double_click({
            let id = id.clone();
            move |s: &mut Workspace, tx| s.begin_rename(id.clone(), tx)
        })
        .on_close({
            let id = id.clone();
            move |s: &mut Workspace, tx| s.request_delete(id.clone(), tx)
        });
    if pinned {
        row = row.trailing(icon(&crate::icons::PIN, 14.0).color(k.c.icon_accent));
    }
    if state.renaming.as_ref() == Some(id) {
        row = row.renaming(
            &state.rename_edit,
            |s: &mut Workspace| &mut s.rename_edit,
            move |s: &mut Workspace, tx| s.commit_rename(tx),
            |s: &mut Workspace, _tx| s.cancel_rename(),
        );
    }
    Some(row.build(k))
}

fn write_main(state: &Workspace, cx: &mut Cx<Workspace>, k: &Kit, layer: &mut Vec<El>) -> El {
    let Some(vault) = &state.vault else {
        return empty_state(
            k,
            "Vault unavailable",
            "Fix the vault path and retry.",
            None,
        );
    };
    let Some(active) = &state.active else {
        return empty_state(
            k,
            "No note selected",
            "Create a note to start writing.",
            Some(
                Button::new("New note")
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Regular)
                    .on_press_tx(|s: &mut Workspace, tx| s.new_note(tx))
                    .build(k),
            ),
        );
    };
    let Some(note) = vault.note(active) else {
        return empty_state(
            k,
            "Note missing",
            "The file was removed from the vault.",
            None,
        );
    };

    let path = path_label(vault, note);
    let input = editor::input(&state.editor, k)
        .on_edit(|s: &mut Workspace| &mut s.editor.edit)
        .on_input_change(|s: &mut Workspace, tx| s.on_editor_change(tx))
        .on_input_selection(|s: &mut Workspace, _tx| s.refresh_wikilink_popup())
        .on_input_key(|s: &mut Workspace, ev, tx| s.on_editor_key(ev, tx))
        .on_pill_press(|s: &mut Workspace, id, _press, tx| s.on_pill_press(id, tx));
    if !state.preview
        && let Some(popup) = wikilink_popup(state, cx, k)
    {
        layer.push(popup);
    }

    let view_switch = SegmentedControl::new(
        &["Source", "Preview"],
        Some(if state.preview { 1 } else { 0 }),
    )
    .icons(&[Some(&icons::EDIT), Some(&icons::EYE)])
    .fit()
    .label("Note view")
    .shortcut(0, crate::shortcuts::shift_chord("P"))
    .shortcut(1, crate::shortcuts::shift_chord("P"))
    .on_pick(|s: &mut Workspace, index, tx| s.set_preview(index == 1, tx))
    .build(k);

    let body: El = if state.preview {
        let preview_key = format!("preview-md-{}", active.as_str().replace('/', "-"));
        let preview_note = active.clone();
        let preview = rune::memo(preview_key, (note.revision, k.dark), move || {
            let rendered = markdown::display_markdown(&note.body);
            Markdown::new(rendered)
                .style(MarkdownStyle::from_kit(k).task_checkbox(
                    16.0,
                    3.0,
                    0.0,
                    None,
                    k.c.bg_accent,
                    k.c.text_inverse,
                    k.c.layer_02,
                    k.c.border_strong,
                ))
                .selectable(true)
                .on_link_tx(|s: &mut Workspace, url, tx| s.open_link_url(url, tx))
                .on_task_tx(move |s: &mut Workspace, _key, item, checked, tx| {
                    s.toggle_preview_task(preview_note.clone(), item, checked, tx)
                })
                .build(k)
        });
        col().key("preview-body").w_full().min_h(0.0).child(preview)
    } else {
        input
    };

    let document = row().w_full().justify_center().child(
        col()
            .w_full()
            .max_w(760.0)
            .px(36.0)
            .py(28.0)
            .gap(14.0)
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .center_y()
                    .child(
                        row()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .gap(8.0)
                            .center_y()
                            .child(icon(&icons::FILE_DOCUMENT, 14.0).color(k.c.icon_muted))
                            .child(text(path).font(k.ty.small).color(k.c.text_muted).truncate()),
                    )
                    .child(view_switch),
            )
            .child(body),
    );
    let scroll = col()
        .key("editor-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(12.0)
        .child(document);
    let status = status_bar(state, k);
    col()
        .key("write-pane")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_base)
        .child(scroll)
        .child(status)
}

fn empty_state(k: &Kit, title: &str, detail: &str, action: Option<El>) -> El {
    let mut panel = col()
        .w_full()
        .h_full()
        .center()
        .gap(10.0)
        .fill(k.c.bg_base)
        .child(text(title).font(k.ty.ui_medium).color(k.c.text_base))
        .child(text(detail).font(k.ty.ui).color(k.c.text_muted));
    if let Some(action) = action {
        panel = panel.child(action);
    }
    panel
}

fn status_bar(state: &Workspace, k: &Kit) -> El {
    let (label, color) = match &state.editor.save {
        SaveState::Clean => ("Saved", k.c.success.fg),
        SaveState::Saving => ("Saving…", k.c.warning.fg),
        SaveState::Error(_) => ("Save failed", k.c.danger.fg),
    };
    let path = state
        .vault
        .as_ref()
        .zip(state.active.as_ref())
        .and_then(|(vault, id)| vault.note(id).map(|note| path_label(vault, note)))
        .unwrap_or_default();
    let mode_style = k.ty.small_medium.tracking(0.7);
    let mut bar = row()
        .key("status-bar")
        .w_full()
        .h(28.0)
        .px(14.0)
        .gap(9.0)
        .center_y()
        .fill(k.c.bg_base)
        .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_base)
        .child(el().size(6.0, 6.0).radius(3.0).fill(color))
        .child(text(label).font(k.ty.small).color(k.c.text_muted))
        .child(text("·").font(k.ty.small).color(k.c.text_faint))
        .child(
            text(path)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .truncate()
                .max_w(360.0),
        )
        .child(spacer());
    if let Some((message, _)) = &state.toast {
        bar = bar.child(
            text(message.clone())
                .font(k.ty.small)
                .color(k.c.text_accent),
        );
    } else {
        bar = bar
            .child(
                text(format!("{} words", state.editor.words))
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            )
            .child(text("·").font(k.ty.small).color(k.c.text_faint))
            .child(
                text(format!("{} chars", state.editor.chars))
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            )
            .child(text("·").font(k.ty.small).color(k.c.text_faint))
            .child(
                text(if state.preview && state.mode == Mode::Write {
                    "PREVIEW".to_string()
                } else {
                    state.mode.label().to_uppercase()
                })
                .font(mode_style)
                .color(k.c.text_muted),
            );
    }
    bar
}

fn build_dialogs(state: &Workspace, k: &Kit, layer: &mut Vec<El>) {
    if state.palette.open {
        palette_dialog(state, k, layer);
    }
    if let Some(id) = &state.pending_delete {
        let title = state
            .vault
            .as_ref()
            .and_then(|v| v.note(id))
            .map(|n| n.title.clone())
            .unwrap_or_else(|| id.as_str().to_owned());
        let cancel = Button::new("Cancel")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .on_press(|s: &mut Workspace| s.pending_delete = None)
            .build(k);
        let delete = Button::new("Delete")
            .variant(ButtonVariant::Danger)
            .control_size(ControlSize::Regular)
            .on_press_tx(|s: &mut Workspace, tx| s.confirm_delete(tx))
            .build(k);
        Dialog::new("delete-note", format!("Delete “{title}”?"))
            .description(
                "The Markdown file moves to the vault's .trash folder, where you can recover it.",
            )
            .width(420.0)
            .fit()
            .open(true)
            .on_close(|s: &mut Workspace| s.pending_delete = None)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .padding(16.0)
                    .pt(4.0)
                    .child(cancel)
                    .child(delete),
            )
            .build(k, layer);
    }
    if state.vault_dialog_open {
        let input = rune::text_input(&state.vault_edit, k.ty.ui)
            .key("vault-path")
            .label("Vault path")
            .single_line()
            .autofocus()
            .w_full()
            .color(k.c.text_base)
            .placeholder("/path/to/Markdown vault", k.c.text_muted)
            .caret(k.c.text_accent, k.selection())
            .on_edit(|s: &mut Workspace| &mut s.vault_edit)
            .on_submit(|s: &mut Workspace, _tx| s.switch_vault());
        let field = row()
            .w_full()
            .h(38.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .radius(k.radius.md)
            .fill(k.c.layer_02)
            .border(1.0, k.c.border_base)
            .child(icon(&icons::FOLDER, 14.0).color(k.c.icon_muted))
            .child(input.grow(1.0).shrink().min_w(0.0));
        let cancel = Button::new("Cancel")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .on_press(|s: &mut Workspace| s.vault_dialog_open = false)
            .build(k);
        let open = Button::new("Open vault")
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Regular)
            .on_press(|s: &mut Workspace| s.switch_vault())
            .build(k);
        Dialog::new("switch-vault", "Switch vault")
            .description("Open an existing folder of Markdown notes or create a new one.")
            .width(560.0)
            .fit()
            .open(true)
            .on_close(|s: &mut Workspace| s.vault_dialog_open = false)
            .child(
                col().w_full().padding(16.0).gap(12.0).child(field).child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .justify_end()
                        .child(cancel)
                        .child(open),
                ),
            )
            .build(k, layer);
    }
    if state.about_open {
        let version = env!("CARGO_PKG_VERSION");
        let path = state.config.vault.display().to_string();
        let close = Button::new("Close")
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Regular)
            .on_press(|s: &mut Workspace| s.about_open = false)
            .build(k);
        let copy = Button::new("Copy version")
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .on_press_tx(move |_s: &mut Workspace, tx| {
                tx.copy(format!("Rune Notes {version}"));
            })
            .build(k);
        Dialog::new("about", "Rune Notes")
            .description("A local-first Markdown workspace with a spatial canvas.")
            .width(460.0)
            .fit()
            .open(true)
            .on_close(|s: &mut Workspace| s.about_open = false)
            .child(
                col()
                    .w_full()
                    .padding(16.0)
                    .gap(8.0)
                    .child(
                        text(format!("Version {version}"))
                            .font(k.ty.ui)
                            .color(k.c.text_base),
                    )
                    .child(
                        text("MIT License · No telemetry · No network")
                            .font(k.ty.small)
                            .color(k.c.text_muted),
                    )
                    .child(
                        text(format!("UI: Rune {}", &crate::RUNE_REV[..12]))
                            .font(k.ty.small)
                            .color(k.c.text_muted),
                    )
                    .child(
                        text(format!("Vault: {path}"))
                            .font(k.ty.small)
                            .color(k.c.text_muted)
                            .truncate(),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .justify_end()
                            .pt(4.0)
                            .child(copy)
                            .child(close),
                    ),
            )
            .build(k, layer);
    }
}

fn palette_dialog(state: &Workspace, k: &Kit, layer: &mut Vec<El>) {
    let input = rune::text_input(&state.palette.query, k.ty.ui)
        .key("palette-input")
        .label("Command palette search")
        .single_line()
        .autofocus()
        .w_full()
        .color(k.c.text_base)
        .placeholder("Search notes and commands…", k.c.text_muted)
        .caret(k.c.text_accent, k.selection())
        .on_edit(|s: &mut Workspace| &mut s.palette.query)
        .on_input_change(|s: &mut Workspace, _tx| s.palette.rebuild())
        .on_input_key(|s: &mut Workspace, ev, tx| s.on_palette_key(ev, tx));
    let query = row()
        .w_full()
        .h(38.0)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .radius(k.radius.md)
        .fill(k.c.layer_02)
        .border(1.0, k.c.border_base)
        .child(icon(&icons::MAGNIFYING_GLASS, 14.0).color(k.c.icon_muted))
        .child(input.grow(1.0).shrink().min_w(0.0));

    let mut list = col().key("palette-list").w_full().gap(2.0).padding(4.0);
    if state.palette.filtered.is_empty() {
        list = list.child(
            row()
                .w_full()
                .h(54.0)
                .center()
                .child(text("No matches").font(k.ty.ui).color(k.c.text_muted)),
        );
    } else {
        for (row_index, item) in state.palette.visible().enumerate() {
            let selected = row_index == state.palette.selected;
            let mut item_row = row()
                .key(format!("palette-row-{row_index}"))
                .w_full()
                .h(42.0)
                .px(10.0)
                .gap(10.0)
                .center_y()
                .radius(k.radius.md)
                .fill(if selected {
                    k.c.pressed
                } else {
                    Color::TRANSPARENT
                })
                .on_press_tx(move |s: &mut Workspace, tx| s.activate_palette_index(row_index, tx))
                .child(icon(item.icon, 14.0).color(if selected {
                    k.c.icon_base
                } else {
                    k.c.icon_muted
                }))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text(item.label.clone())
                                .font(k.ty.ui)
                                .color(k.c.text_base)
                                .truncate(),
                        )
                        .child(
                            text(item.detail.clone())
                                .font(k.ty.caption())
                                .color(k.c.text_muted)
                                .truncate_middle(),
                        ),
                );
            if !item.shortcut.is_empty() {
                item_row = item_row.child(
                    text(item.shortcut.clone())
                        .font(k.ty.small)
                        .color(k.c.text_muted),
                );
            }
            list = list.child(item_row);
        }
    }

    let footer = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .pt(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted)
        .child(
            text("↑↓ navigate   ↵ open   esc close")
                .font(k.ty.small)
                .color(k.c.text_muted),
        )
        .child(spacer())
        .child(
            text("Notes + commands")
                .font(k.ty.small)
                .color(k.c.text_muted),
        );
    let body = col()
        .w_full()
        .gap(8.0)
        .padding(16.0)
        .child(query)
        .child(
            col()
                .key("palette-scroll")
                .w_full()
                .h(314.0)
                .min_h(0.0)
                .clip_soft(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(12.0)
                .child(list),
        )
        .child(footer);
    Dialog::new("command-palette", "Command palette")
        .description("Jump to a note or run a command")
        .width(620.0)
        .fit()
        .open(true)
        .on_close(|s: &mut Workspace| s.palette.close())
        .child(body)
        .build(k, layer);
}

fn wikilink_popup(state: &Workspace, cx: &mut Cx<Workspace>, k: &Kit) -> Option<El> {
    let popup = state.editor.popup.as_ref()?;
    let caret = cx
        .caret("editor-input")
        .unwrap_or([420.0, 320.0, 1.0, 18.0]);
    let (window_w, window_h) = cx.window_size();
    let width = 310.0;
    let left = caret[0].clamp(12.0, (window_w - width - 12.0).max(12.0));
    let rows = popup.suggestions.len().min(6) as f32;
    let list_h = 8.0 + rows * 34.0 + (rows - 1.0).max(0.0) * 2.0;
    let panel_h = 28.0 + list_h;
    let below = caret[1] + caret[3] + 6.0;
    let top = if below + panel_h <= window_h - 12.0 {
        below
    } else {
        (caret[1] - panel_h - 6.0).max(12.0)
    };
    let mut list = col().w_full().gap(2.0).padding(4.0);
    for (index, suggestion) in popup.suggestions.iter().enumerate() {
        let selected = index == popup.selected;
        let (label, detail, glyph) = match suggestion {
            WikiSuggestion::Note { title, .. } => {
                (title.clone(), "Open note", &icons::FILE_DOCUMENT)
            }
            WikiSuggestion::Create { title } => {
                (format!("Create “{title}”"), "New note", &icons::PLUS)
            }
        };
        list = list.child(
            row()
                .key(format!("wiki-suggestion-{index}"))
                .w_full()
                .h(34.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(k.radius.sm)
                .fill(if selected {
                    k.c.pressed
                } else {
                    Color::TRANSPARENT
                })
                .on_press_tx(move |s: &mut Workspace, tx| s.choose_wikilink(index, tx))
                .child(icon(glyph, 14.0).color(if selected {
                    k.c.icon_accent
                } else {
                    k.c.icon_muted
                }))
                .child(
                    col().grow(1.0).shrink().min_w(0.0).child(
                        text(label)
                            .font(k.ty.ui_compact)
                            .color(k.c.text_base)
                            .truncate(),
                    ),
                )
                .child(text(detail).font(k.ty.small).color(k.c.text_muted)),
        );
    }
    let panel = col()
        .key("wikilink-popup")
        .absolute(left, top)
        .w(width)
        .max_h(280.0)
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .child(
            row()
                .w_full()
                .h(28.0)
                .px(12.0)
                .gap(10.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
                .child(icon(&icons::FILE_TREE, 14.0).color(k.c.icon_muted))
                .child(
                    text(if popup.query.trim().is_empty() {
                        "Link".to_owned()
                    } else {
                        format!("Link · {}", popup.query)
                    })
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .truncate(),
                ),
        )
        .child(
            col()
                .key("wikilink-scroll")
                .w_full()
                .h(list_h)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(12.0)
                .child(list),
        );
    Some(k.elevate(panel, &k.elevation.overlay).raise())
}

fn error_view(_state: &Workspace, error: &str, k: &Kit) -> El {
    let retry = Button::new("Retry")
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Regular)
        .on_press_tx(|s: &mut Workspace, _tx| s.retry_vault())
        .build(k);
    let reveal = Button::new("Reveal folder")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .on_press_tx(|s: &mut Workspace, tx| {
            if let Some(parent) = s.config.vault.parent()
                && let Err(error) = tx.reveal_path(parent)
            {
                s.toast(format!("Could not reveal folder: {error}"));
            }
        })
        .build(k);
    col().w_full().h_full().center().fill(k.c.bg_deep).child(
        col()
            .w(520.0)
            .padding(28.0)
            .gap(12.0)
            .radius(k.radius.lg)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_base)
            .child(
                text("Vault unavailable")
                    .font(k.ty.body_medium)
                    .color(k.c.text_base),
            )
            .child(
                text(error.to_owned())
                    .font(k.ty.small)
                    .color(k.c.text_muted),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(reveal)
                    .child(retry),
            ),
    )
}

pub fn on_app_key(state: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    handle_global(state, ev, tx)
}

fn handle_global(state: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let cmd = ev.mods.cmd;
    if cmd && ev.mods.shift && ev.key == Key::Command('p') {
        state.toggle_preview(tx);
        return true;
    }
    if cmd {
        match &ev.key {
            Key::Command('n') => {
                state.new_note(tx);
                return true;
            }
            Key::Command('k') => {
                state.open_palette(tx);
                return true;
            }
            Key::Command('e') => {
                state.toggle_mode(tx);
                return true;
            }
            Key::Command('\\') | Key::Command('|') => {
                state.toggle_sidebar(tx);
                return true;
            }
            Key::Command('f') => {
                state.focus_search(tx);
                return true;
            }
            Key::Command('s') => {
                state.save_now(tx);
                return true;
            }
            Key::Command('1') => {
                if state.mode != Mode::Canvas {
                    state.set_mode(Mode::Canvas, tx);
                }
                state.canvas.fit_requested = true;
                state.toast("Fit canvas");
                tx.request_poll();
                return true;
            }
            Key::Command('0') => {
                if state.mode != Mode::Canvas {
                    state.set_mode(Mode::Canvas, tx);
                }
                let viewport = state.canvas.viewport;
                state.canvas.camera.reset_100(viewport);
                state.toast("100%");
                tx.instant();
                return true;
            }
            Key::Command('=') | Key::Command('+') => {
                state.zoom_canvas(1.1, tx);
                return true;
            }
            Key::Command('-') => {
                state.zoom_canvas(0.9, tx);
                return true;
            }
            _ => {}
        }
    }
    if ev.key == Key::Text("/".into()) && !tx.text_focused() {
        state.focus_search(tx);
        return true;
    }
    if ev.key == Key::Escape {
        if state.editor.popup.is_some() {
            state.editor.popup = None;
            return true;
        }
        if state.palette.open {
            state.palette.close();
            return true;
        }
        if state.pending_delete.is_some() {
            state.pending_delete = None;
            return true;
        }
        if state.renaming.is_some() {
            state.cancel_rename();
            return true;
        }
        if state.canvas.editing.is_some() {
            state.commit_card_edit(tx);
            return true;
        }
        if state.canvas.selected.is_some() {
            state.canvas.selected = None;
            return true;
        }
    }
    false
}

impl Workspace {
    fn visible_notes(&self) -> Vec<NoteId> {
        let Some(vault) = &self.vault else {
            return Vec::new();
        };
        vault.search_notes(&self.search_query, 200)
    }

    fn open_palette(&mut self, tx: &mut Tx) {
        if self.palette.open {
            self.palette.close();
            return;
        }
        let notes = self
            .vault
            .as_ref()
            .map(|vault| {
                vault
                    .sorted_ids()
                    .into_iter()
                    .filter_map(|id| {
                        vault
                            .note(&id)
                            .map(|note| (id.clone(), note.title.clone(), path_label(vault, note)))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.palette.open(&notes);
        tx.focus("palette-input", true);
    }

    fn on_palette_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if ev.mods.cmd && ev.key == Key::Command('k') {
            self.palette.close();
            return true;
        }
        match ev.key {
            Key::Escape => {
                self.palette.close();
                true
            }
            Key::Down => {
                self.palette.move_selection(1);
                let key = format!("palette-row-{}", self.palette.selected);
                tx.scroll_into_view(key);
                true
            }
            Key::Up => {
                self.palette.move_selection(-1);
                let key = format!("palette-row-{}", self.palette.selected);
                tx.scroll_into_view(key);
                true
            }
            Key::Enter => {
                self.activate_palette_index(self.palette.selected, tx);
                true
            }
            _ => false,
        }
    }

    fn activate_palette_index(&mut self, index: usize, tx: &mut Tx) {
        if self.palette.selected != index {
            self.palette.selected = index;
        }
        let Some(action) = self.palette.selected_action() else {
            return;
        };
        self.palette.close();
        self.dispatch(action, tx);
    }

    fn dispatch(&mut self, action: PaletteAction, tx: &mut Tx) {
        match action {
            PaletteAction::OpenNote(id) => {
                self.select_note(id.clone(), tx);
                if self.mode == Mode::Canvas {
                    self.canvas.selected = Some(id.clone());
                    self.canvas.bring_to_front(&id);
                    self.canvas.center_pending = Some(id.clone());
                    tx.instant();
                }
            }
            PaletteAction::NewNote => self.new_note(tx),
            PaletteAction::ToggleMode => self.toggle_mode(tx),
            PaletteAction::ToggleSidebar => self.toggle_sidebar(tx),
            PaletteAction::ToggleTheme => self.toggle_theme(tx),
            PaletteAction::DailyNote => self.create_daily(tx),
            PaletteAction::ExportNote => self.export_note(tx),
            PaletteAction::RevealVault => self.reveal_vault(tx),
            PaletteAction::RevealTrash => self.reveal_trash(tx),
            PaletteAction::SwitchVault => self.open_vault_dialog(tx),
            PaletteAction::About => self.about_open = true,
        }
    }

    fn new_note(&mut self, tx: &mut Tx) {
        let title = self.unique_untitled();
        let position = if self.mode == Mode::Canvas {
            Some(self.canvas.new_card_position())
        } else {
            None
        };
        let Some(vault) = &mut self.vault else {
            return;
        };
        match vault.create_note(&title, position) {
            Ok(id) => {
                self.sync_canvas();
                self.select_note(id.clone(), tx);
                if self.mode == Mode::Canvas {
                    self.canvas.selected = Some(id.clone());
                    self.canvas.bring_to_front(&id);
                    self.begin_card_edit(id, tx);
                }
                self.toast("Note created");
            }
            Err(error) => self.toast(format!("Could not create note: {error}")),
        }
        self.config.save();
    }

    fn unique_untitled(&self) -> String {
        let Some(vault) = &self.vault else {
            return "Untitled".into();
        };
        if !vault.notes.values().any(|n| n.title == "Untitled") {
            return "Untitled".into();
        }
        for n in 2..1000 {
            let candidate = format!("Untitled {n}");
            if !vault.notes.values().any(|note| note.title == candidate) {
                return candidate;
            }
        }
        "Untitled".into()
    }

    fn create_daily(&mut self, tx: &mut Tx) {
        let date = current_date();
        let Some(vault) = &mut self.vault else {
            return;
        };
        let position = if self.mode == Mode::Canvas {
            Some(self.canvas.new_card_position())
        } else {
            None
        };
        match vault.create_daily(&date) {
            Ok(id) => {
                if let Some(node) = vault.node_mut(&id)
                    && let Some((x, y)) = position
                {
                    node.x = x;
                    node.y = y;
                }
                self.sync_canvas();
                self.select_note(id, tx);
                self.toast(format!("Daily note · {date}"));
            }
            Err(error) => self.toast(format!("Could not create daily note: {error}")),
        }
    }

    fn select_note(&mut self, id: NoteId, tx: &mut Tx) {
        let k = self.kit();
        if self.active.as_ref() == Some(&id) && self.mode == Mode::Write {
            tx.focus("editor-input", true);
            return;
        }
        self.commit_card_edit(tx);
        if let Some(previous) = self.active.clone()
            && let Some(vault) = &mut self.vault
            && vault.dirty.contains_key(&previous)
        {
            vault.save_note(&previous);
        }
        self.active = Some(id.clone());
        if let Some(note) = self.vault.as_ref().and_then(|v| v.note(&id)) {
            self.editor.load(note, k);
            self.editor.save = SaveState::Clean;
        }
        self.search_selected = 0;
        if self.mode == Mode::Canvas {
            self.canvas.selected = Some(id.clone());
            self.canvas.bring_to_front(&id);
        }
        if self.mode == Mode::Write {
            tx.focus("editor-input", true);
        }
        self.config.last_note = Some(id.as_str().to_owned());
        self.config.save();
    }

    fn set_mode(&mut self, mode: Mode, tx: &mut Tx) {
        if self.mode == mode {
            return;
        }
        self.commit_card_edit(tx);
        self.mode = mode;
        self.config.mode = mode;
        self.config.save();
        if mode == Mode::Canvas {
            self.sync_canvas();
            if let Some(active) = &self.active {
                self.canvas.selected = Some(active.clone());
                self.canvas.bring_to_front(active);
                self.canvas.center_pending = Some(active.clone());
            } else {
                self.canvas.fit_requested = true;
            }
        } else if let Some(active) = &self.active {
            if let Some(note) = self.vault.as_ref().and_then(|v| v.note(active)) {
                self.editor.load(note, self.kit());
            }
            tx.focus("editor-input", true);
        }
        tx.instant();
    }

    fn toggle_preview_task(&mut self, id: NoteId, item: usize, checked: bool, _tx: &mut Tx) {
        let k = self.kit();
        let Some(vault) = &mut self.vault else {
            return;
        };
        let Some(body) = vault
            .note(&id)
            .and_then(|note| markdown::toggle_task_nth(&note.body, item, checked))
        else {
            return;
        };
        let info = markdown::inspect(&body, &id.fallback_title());
        vault.update_body_info(&id, body.clone(), &info);
        if self.active.as_ref() == Some(&id) {
            self.editor.replace_with_info(body, &info, k);
        }
        self.editor.save = SaveState::Saving;
        self.schedule_save();
    }

    fn toggle_preview(&mut self, tx: &mut Tx) {
        self.set_preview(!self.preview, tx);
    }

    fn set_preview(&mut self, preview: bool, tx: &mut Tx) {
        if self.preview == preview {
            return;
        }
        self.preview = preview;
        self.config.preview = preview;
        self.config.save();
        tx.instant();
    }

    fn toggle_mode(&mut self, tx: &mut Tx) {
        let mode = if self.mode == Mode::Write {
            Mode::Canvas
        } else {
            Mode::Write
        };
        self.set_mode(mode, tx);
    }

    fn toggle_sidebar(&mut self, tx: &mut Tx) {
        self.sidebar.toggle();
        tx.instant();
    }

    fn focus_search(&mut self, tx: &mut Tx) {
        if !self.sidebar.is_open() {
            self.sidebar.set_open(true);
        }
        self.search_query = self.search.text.clone();
        tx.focus("sidebar-search", true);
    }

    fn on_search_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        match ev.key {
            Key::Escape => {
                self.search = TextEdit::new("");
                self.search_query.clear();
                self.search_selected = 0;
                tx.focus("editor-input", true);
                true
            }
            Key::Down => {
                let len = self.visible_notes().len();
                if len > 0 {
                    self.search_selected = (self.search_selected + 1).min(len - 1);
                }
                true
            }
            Key::Up => {
                self.search_selected = self.search_selected.saturating_sub(1);
                true
            }
            Key::Enter => {
                if let Some(id) = self.visible_notes().get(self.search_selected).cloned() {
                    self.select_note(id, tx);
                }
                true
            }
            _ => false,
        }
    }

    fn on_editor_change(&mut self, _tx: &mut Tx) {
        let Some(active) = self.active.clone() else {
            return;
        };
        let text = self.editor.edit.text.clone();
        let info = markdown::inspect(&text, &active.fallback_title());
        self.editor.apply_info(&text, &info, self.kit());
        if let Some(vault) = &mut self.vault {
            vault.update_body_info(&active, text, &info);
        }
        self.editor.save = SaveState::Saving;
        self.refresh_wikilink_popup();
        self.schedule_save();
    }

    fn on_editor_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if let Some(popup) = &mut self.editor.popup {
            match ev.key {
                Key::Up => {
                    let len = popup.suggestions.len();
                    if len > 0 {
                        popup.selected = popup.selected.saturating_sub(1);
                    }
                    tx.scroll_into_view(format!("wiki-suggestion-{}", popup.selected));
                    return true;
                }
                Key::Down => {
                    let len = popup.suggestions.len();
                    if len > 0 {
                        popup.selected = (popup.selected + 1).min(len - 1);
                    }
                    tx.scroll_into_view(format!("wiki-suggestion-{}", popup.selected));
                    return true;
                }
                Key::Enter | Key::Tab => {
                    let index = popup.selected;
                    self.choose_wikilink(index, tx);
                    return true;
                }
                Key::Escape => {
                    self.editor.popup = None;
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn on_pill_press(&mut self, id: &str, tx: &mut Tx) -> bool {
        if let Some(target) = id.strip_prefix("wiki:") {
            if let Some(note_id) = self.vault.as_ref().and_then(|v| v.resolve_link(target)) {
                self.select_note(note_id.clone(), tx);
                if self.mode == Mode::Canvas {
                    self.canvas.selected = Some(note_id.clone());
                    self.canvas.bring_to_front(&note_id);
                    self.canvas.center_pending = Some(note_id.clone());
                    tx.instant();
                }
                return true;
            }
        } else if let Some(rest) = id.strip_prefix("task:")
            && let Some((start, _)) = rest.split_once(':')
            && let Ok(start) = start.parse::<usize>()
            && self.editor.toggle_task(start)
        {
            self.on_editor_change(tx);
            return true;
        }
        false
    }

    fn refresh_wikilink_popup(&mut self) {
        let text = self.editor.edit.text.clone();
        let caret = self.editor.edit.focus.min(text.len());
        let Some((start, query)) = markdown::wikilink_query(&text, caret) else {
            self.editor.popup = None;
            return;
        };
        let mut suggestions = Vec::new();
        if let Some(vault) = &self.vault {
            let lower = query.to_lowercase();
            let mut notes: Vec<(usize, String, NoteId, String)> = vault
                .notes
                .iter()
                .filter_map(|(id, note)| {
                    let title = note.title.to_lowercase();
                    let rank = if title.starts_with(&lower) {
                        0
                    } else if title.contains(&lower) {
                        1
                    } else if id.as_str().to_lowercase().contains(&lower) {
                        2
                    } else {
                        return None;
                    };
                    Some((rank, note.title.clone(), id.clone(), note.title.clone()))
                })
                .collect();
            notes.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            for (_, _, id, title) in notes.into_iter().take(8) {
                suggestions.push(WikiSuggestion::Note { id, title });
            }
            if !query.trim().is_empty()
                && !vault
                    .notes
                    .values()
                    .any(|note| note.title.eq_ignore_ascii_case(query.trim()))
            {
                suggestions.push(WikiSuggestion::Create {
                    title: query.trim().to_owned(),
                });
            }
        }
        if suggestions.is_empty() {
            self.editor.popup = None;
            return;
        }
        let previous = self.editor.popup.take();
        let selected = previous
            .filter(|p| p.start == start && p.query == query)
            .map(|p| p.selected.min(suggestions.len().saturating_sub(1)))
            .unwrap_or(0);
        self.editor.popup = Some(WikiPopup {
            start,
            query,
            selected,
            suggestions,
        });
    }

    fn choose_wikilink(&mut self, index: usize, tx: &mut Tx) {
        let Some(popup) = self.editor.popup.clone() else {
            return;
        };
        let Some(suggestion) = popup.suggestions.get(index).cloned() else {
            return;
        };
        let target = match suggestion {
            WikiSuggestion::Note { title, .. } => title,
            WikiSuggestion::Create { title } => {
                let position = if self.mode == Mode::Canvas {
                    Some(self.canvas.new_card_position())
                } else {
                    None
                };
                if let Some(vault) = &mut self.vault {
                    match vault.create_note(&title, position) {
                        Ok(_) => self.sync_canvas(),
                        Err(error) => {
                            self.toast(format!("Could not create note: {error}"));
                            return;
                        }
                    }
                }
                title
            }
        };
        let caret = self.editor.edit.focus.min(self.editor.edit.text.len());
        self.editor.insert_wikilink(popup.start, caret, &target);
        self.editor.popup = None;
        self.on_editor_change(tx);
        tx.focus("editor-input", true);
    }

    fn schedule_save(&mut self) {
        if self.save_timer {
            return;
        }
        self.save_timer = true;
        schedule_save(&self.waker, Duration::from_millis(300));
    }

    fn save_now(&mut self, tx: &mut Tx) {
        if let Some(active) = self.active.clone()
            && let Some(vault) = &mut self.vault
            && vault.dirty.contains_key(&active)
        {
            vault.save_note(&active);
            self.editor.save = SaveState::Clean;
        }
        if let Some(vault) = &mut self.vault {
            vault.save_canvas();
        }
        self.save_timer = false;
        self.toast("Saved");
        tx.instant();
    }

    fn toast(&mut self, message: impl Into<String>) {
        self.toast = Some((message.into(), Instant::now()));
    }

    fn toggle_theme(&mut self, tx: &mut Tx) {
        self.config.dark = !self.config.dark;
        self.config.save();
        let text = self.editor.edit.text.clone();
        self.editor.refresh(&text, self.kit());
        tx.set_color_scheme(if self.config.dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        });
        tx.instant();
    }

    fn export_note(&mut self, tx: &mut Tx) {
        let Some(note) = self
            .vault
            .as_ref()
            .zip(self.active.as_ref())
            .and_then(|(v, id)| v.note(id))
        else {
            self.toast("No note to export");
            return;
        };
        tx.copy(note.body.clone());
        self.toast("Note copied to clipboard");
    }

    fn open_vault_dialog(&mut self, tx: &mut Tx) {
        self.vault_edit = TextEdit::new(self.config.vault.display().to_string());
        self.vault_edit
            .set_caret(self.config.vault.display().to_string().len());
        self.vault_dialog_open = true;
        tx.focus("vault-path", true);
    }

    fn switch_vault(&mut self) {
        let path = PathBuf::from(self.vault_edit.text.trim());
        if path.as_os_str().is_empty() {
            self.toast("Enter a vault path");
            return;
        }
        if let Some(vault) = &mut self.vault {
            vault.flush_all();
        }
        self.config.vault = path;
        self.config.last_note = None;
        self.config.save();
        self.open_vault();
        self.vault_dialog_open = false;
        self.toast(if self.vault.is_some() {
            "Vault opened"
        } else {
            "Could not open vault"
        });
    }

    fn reveal_trash(&mut self, tx: &mut Tx) {
        let Some(vault) = &self.vault else {
            return;
        };
        let trash = vault.root.join(".trash");
        if let Err(error) = std::fs::create_dir_all(&trash) {
            self.toast(format!("Could not open trash: {error}"));
            return;
        }
        match tx.reveal_path(&trash) {
            Ok(()) => self.toast("Trash revealed"),
            Err(error) => self.toast(format!("Could not reveal trash: {error}")),
        }
    }

    fn reveal_vault(&mut self, tx: &mut Tx) {
        let Some(vault) = &self.vault else {
            return;
        };
        match tx.reveal_path(&vault.root) {
            Ok(()) => self.toast("Vault revealed"),
            Err(error) => self.toast(format!("Could not reveal vault: {error}")),
        }
    }

    fn begin_rename(&mut self, id: NoteId, tx: &mut Tx) {
        let Some(note) = self.vault.as_ref().and_then(|v| v.note(&id)) else {
            return;
        };
        self.rename_edit = TextEdit::new(note.title.clone());
        self.rename_edit.set_caret(note.title.len());
        self.rename_edit.focused = true;
        self.renaming = Some(id);
        tx.focus("rename", true);
    }

    fn commit_rename(&mut self, _tx: &mut Tx) {
        let k = self.kit();
        let Some(id) = self.renaming.clone() else {
            return;
        };
        let title = self.rename_edit.text.trim().to_owned();
        if title.is_empty() {
            self.cancel_rename();
            return;
        }
        let Some(vault) = &mut self.vault else {
            self.cancel_rename();
            return;
        };
        match vault.rename_note(&id, &title) {
            Ok(new_id) => {
                if self.active.as_ref() == Some(&id) {
                    self.active = Some(new_id.clone());
                    if let Some(note) = vault.note(&new_id) {
                        self.editor.load(note, k);
                    }
                }
                self.renaming = None;
                self.sync_canvas();
                self.toast("Note renamed");
            }
            Err(error) => {
                self.toast(format!("Could not rename note: {error}"));
                self.renaming = None;
            }
        }
    }

    fn cancel_rename(&mut self) {
        self.renaming = None;
        self.rename_edit = TextEdit::new("");
    }

    fn request_delete(&mut self, id: NoteId, _tx: &mut Tx) {
        self.pending_delete = Some(id);
    }

    fn confirm_delete(&mut self, tx: &mut Tx) {
        let k = self.kit();
        let Some(id) = self.pending_delete.take() else {
            return;
        };
        if self.active.as_ref() == Some(&id) {
            self.commit_card_edit(tx);
        }
        if self.canvas.editing.as_ref() == Some(&id) {
            self.canvas.end_edit();
        }
        let Some(vault) = &mut self.vault else {
            return;
        };
        match vault.delete_note(&id) {
            Ok(()) => {
                if self.active.as_ref() == Some(&id) {
                    self.active = None;
                    self.editor = EditorState::default();
                    if let Some(next) = vault.sorted_ids().into_iter().next() {
                        self.active = Some(next.clone());
                        if let Some(note) = vault.note(&next) {
                            self.editor.load(note, k);
                        }
                    }
                }
                self.sync_canvas();
                self.toast("Note deleted");
            }
            Err(error) => self.toast(format!("Could not delete note: {error}")),
        }
    }

    fn zoom_canvas(&mut self, factor: f32, tx: &mut Tx) {
        if self.mode != Mode::Canvas {
            self.set_mode(Mode::Canvas, tx);
        }
        let at = [self.canvas.viewport[0] * 0.5, self.canvas.viewport[1] * 0.5];
        self.canvas.camera.zoom_at(factor, at);
        tx.instant();
    }

    fn begin_card_edit(&mut self, id: NoteId, tx: &mut Tx) {
        self.commit_card_edit(tx);
        let Some(note) = self.vault.as_ref().and_then(|v| v.note(&id)) else {
            return;
        };
        self.canvas.begin_edit(id.clone(), note.body.clone());
        self.canvas.selected = Some(id.clone());
        self.canvas.bring_to_front(&id);
        let key = format!("card-editor-{}", id.as_str());
        tx.focus(key, true);
    }

    fn on_card_edit_change(&mut self, _tx: &mut Tx) {
        let Some(id) = self.canvas.editing.clone() else {
            return;
        };
        let text = self.canvas.edit.text.clone();
        let info = markdown::inspect(&text, &id.fallback_title());
        if let Some(vault) = &mut self.vault {
            vault.update_body_info(&id, text, &info);
        }
        if self.active.as_ref() == Some(&id) {
            self.editor.words = info.words;
            self.editor.chars = info.chars;
            self.editor.save = SaveState::Saving;
        }
        self.schedule_save();
    }

    fn commit_card_edit(&mut self, tx: &mut Tx) {
        let Some(id) = self.canvas.editing.take() else {
            return;
        };
        let k = self.kit();
        let text = self.canvas.edit.text.clone();
        let info = markdown::inspect(&text, &id.fallback_title());
        if let Some(vault) = &mut self.vault {
            vault.update_body_info(&id, text.clone(), &info);
            vault.save_note(&id);
        }
        if self.active.as_ref() == Some(&id) {
            self.editor.replace_with_info(text, &info, k);
            self.editor.save = SaveState::Clean;
        }
        self.canvas.end_edit();
        tx.instant();
    }

    fn select_card(&mut self, id: NoteId, tx: &mut Tx) {
        if self.canvas.editing.as_ref() != Some(&id) {
            self.commit_card_edit(tx);
        }
        self.canvas.selected = Some(id.clone());
        self.canvas.bring_to_front(&id);
        if self.active.as_ref() != Some(&id) {
            self.select_note(id, tx);
        }
        tx.instant();
    }

    fn on_card_drag(&mut self, id: NoteId, drag: &mut rune::Drag, tx: &mut Tx) {
        if self.canvas.space_held || self.canvas.middle_down {
            return;
        }
        match drag.phase {
            rune::Phase::Down => {
                self.close_card_edit_if_other(&id, tx);
                self.canvas.selected = Some(id.clone());
                self.canvas.bring_to_front(&id);
                if let Some(node) = self.vault.as_ref().and_then(|v| v.node(&id)).copied() {
                    self.canvas.drag = Some(canvas::CardDrag {
                        id,
                        start_x: node.x,
                        start_y: node.y,
                    });
                }
            }
            rune::Phase::Move => {
                let shift = tx.mods().shift;
                if let Some(vault) = &mut self.vault {
                    let mut nodes = std::mem::take(&mut vault.canvas.nodes);
                    self.canvas.apply_drag(drag.dx, drag.dy, shift, &mut nodes);
                    vault.canvas.nodes = nodes;
                }
                tx.instant();
            }
            rune::Phase::Up => {
                self.canvas.drag = None;
                if let Some(vault) = &mut self.vault {
                    vault.mark_canvas_dirty();
                }
                tx.instant();
            }
        }
    }

    fn on_card_resize(&mut self, id: NoteId, drag: &mut rune::Drag, tx: &mut Tx) {
        if self.canvas.space_held || self.canvas.middle_down {
            return;
        }
        match drag.phase {
            rune::Phase::Down => {
                if let Some(node) = self.vault.as_ref().and_then(|v| v.node(&id)).copied() {
                    self.canvas.resize = Some(canvas::CardResize {
                        id,
                        start_w: node.width,
                        start_h: node.height,
                    });
                }
            }
            rune::Phase::Move => {
                if let Some(vault) = &mut self.vault {
                    let mut nodes = std::mem::take(&mut vault.canvas.nodes);
                    self.canvas.apply_resize(drag.dx, drag.dy, &mut nodes);
                    vault.canvas.nodes = nodes;
                }
                tx.instant();
            }
            rune::Phase::Up => {
                self.canvas.resize = None;
                if let Some(vault) = &mut self.vault {
                    vault.mark_canvas_dirty();
                }
                tx.instant();
            }
        }
    }

    fn close_card_edit_if_other(&mut self, id: &NoteId, tx: &mut Tx) {
        if self
            .canvas
            .editing
            .as_ref()
            .is_some_and(|editing| editing != id)
        {
            self.commit_card_edit(tx);
        }
    }

    fn toggle_pin(&mut self, id: NoteId, tx: &mut Tx) {
        if let Some(vault) = &mut self.vault {
            if let Some(node) = vault.node_mut(&id) {
                node.pinned = !node.pinned;
            }
            vault.mark_canvas_dirty();
        }
        self.sync_canvas();
        self.canvas.bring_to_front(&id);
        tx.instant();
    }

    fn toggle_collapse(&mut self, id: NoteId, tx: &mut Tx) {
        if let Some(vault) = &mut self.vault {
            if let Some(node) = vault.node_mut(&id) {
                node.collapsed = !node.collapsed;
            }
            vault.mark_canvas_dirty();
        }
        tx.instant();
    }

    fn focus_note_in_writer(&mut self, id: NoteId, tx: &mut Tx) {
        self.commit_card_edit(tx);
        self.select_note(id, tx);
        self.set_mode(Mode::Write, tx);
        tx.focus("editor-input", true);
    }

    fn open_link_url(&mut self, url: &str, tx: &mut Tx) {
        if let Some(target) = url.strip_prefix("rune-note:") {
            let target = target.replace("%20", " ");
            if let Some(id) = self.vault.as_ref().and_then(|v| v.resolve_link(&target)) {
                self.canvas.selected = Some(id.clone());
                self.canvas.bring_to_front(&id);
                if self.mode == Mode::Canvas {
                    self.canvas.center_pending = Some(id.clone());
                } else {
                    self.select_note(id, tx);
                }
                tx.instant();
            }
        } else if (url.starts_with("http://") || url.starts_with("https://"))
            && let Err(error) = tx.open_url(url)
        {
            self.toast(format!("Could not open link: {error}"));
        }
    }

    fn new_card_at_center(&mut self, tx: &mut Tx) {
        let title = self.unique_untitled();
        let position = Some(self.canvas.new_card_position());
        let Some(vault) = &mut self.vault else {
            return;
        };
        match vault.create_note(&title, position) {
            Ok(id) => {
                self.sync_canvas();
                self.canvas.selected = Some(id.clone());
                self.canvas.bring_to_front(&id);
                self.select_note(id.clone(), tx);
                self.begin_card_edit(id, tx);
                self.toast("Card created");
            }
            Err(error) => self.toast(format!("Could not create card: {error}")),
        }
    }

    fn auto_arrange(&mut self, tx: &mut Tx) {
        if let Some(vault) = &mut self.vault {
            self.canvas.auto_arrange(&mut vault.canvas.nodes);
            vault.mark_canvas_dirty();
        }
        tx.instant();
        tx.request_poll();
        self.toast("Cards arranged");
    }
}

fn canvas_main(state: &Workspace, _cx: &mut Cx<Workspace>, k: &Kit, _layer: &mut Vec<El>) -> El {
    let viewport = state.canvas.viewport;
    let camera = state.canvas.camera;
    let grid = rune::canvas(canvas::grid_shape(
        viewport,
        camera,
        k.c.border_muted.alpha(0.06),
        k.c.border_base.alpha(0.13),
    ))
    .key("canvas-grid")
    .absolute(0.0, 0.0)
    .size(viewport[0], viewport[1]);

    let edges = state
        .vault
        .as_ref()
        .map(|vault| state.canvas.edges(&vault.canvas.nodes, &vault.note_links()))
        .unwrap_or_default();
    let links = rune::canvas(canvas::links_shape(&edges, k.c.text_accent.alpha(0.42)))
        .key("canvas-links")
        .absolute(0.0, 0.0)
        .size(viewport[0], viewport[1]);

    let mut world = el()
        .key("canvas-world")
        .absolute(0.0, 0.0)
        .size(canvas::WORLD_SIZE, canvas::WORLD_SIZE)
        .origin(0.0, 0.0)
        .scale(camera.zoom)
        .offset(camera.pan[0], camera.pan[1]);
    if let Some(vault) = &state.vault {
        let mut ordered = state.canvas.z.clone();
        for id in vault.canvas.nodes.keys() {
            let id = NoteId::new(id.clone());
            if !ordered.contains(&id) {
                ordered.push(id);
            }
        }
        for id in ordered {
            if let Some(card) = canvas_card(state, &id, k) {
                world = world.child(card);
            }
        }
    }

    let mut root = el()
        .key("canvas-viewport")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_soft(0.0)
        .focusable(true)
        .on_layout_tx(|s: &mut Workspace, rect, tx| {
            let next = [rect[2].max(1.0), rect[3].max(1.0)];
            if !s.canvas.viewport_measured || s.canvas.viewport != next {
                s.canvas.viewport = next;
                s.canvas.viewport_measured = true;
                tx.request_poll();
            }
        })
        .on_pointer_move_local(|s: &mut Workspace, p, tx| {
            if s.canvas.middle_down || (s.canvas.space_held && p.pressing) {
                let point = [p.x, p.y];
                let dx = point[0] - s.canvas.last_pointer[0];
                let dy = point[1] - s.canvas.last_pointer[1];
                s.canvas.last_pointer = point;
                s.canvas.camera.pan_by(dx, dy);
                tx.instant();
            } else {
                s.canvas.last_pointer = [p.x, p.y];
            }
        })
        .on_wheel(|s: &mut Workspace, ev: WheelEvent, tx| {
            s.canvas.on_wheel(&ev);
            tx.instant();
            true
        })
        .on_magnify(|s: &mut Workspace, ev: MagnifyEvent, tx| {
            s.canvas.on_magnify(&ev);
            tx.instant();
            true
        })
        .on_background_press_tx(|s: &mut Workspace, tx| {
            s.commit_card_edit(tx);
            s.canvas.selected = None;
            tx.focus("canvas-viewport", false);
            tx.instant();
        })
        .on_key(|s: &mut Workspace, ev, _tx| {
            if ev.key == Key::Text(" ".into()) {
                s.canvas.space_held = true;
                return true;
            }
            false
        })
        .child(grid)
        .child(links)
        .child(world);

    if let Some(vault) = &state.vault {
        if vault.canvas.nodes.is_empty() {
            root = root.child(
                col()
                    .w_full()
                    .h_full()
                    .center()
                    .gap(10.0)
                    .child(
                        text("No cards yet")
                            .font(k.ty.ui_medium)
                            .color(k.c.text_muted),
                    )
                    .child(
                        text("Create a card at the centre of the canvas.")
                            .font(k.ty.small)
                            .color(k.c.text_muted),
                    )
                    .child(
                        Button::new("New card")
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Small)
                            .icon(&icons::GRID_PLUS)
                            .on_press_tx(|s: &mut Workspace, tx| s.new_card_at_center(tx))
                            .build(k),
                    ),
            );
        } else {
            let minimap = minimap_ui(state, vault, k, viewport);
            root = root.child(minimap);
        }
    }
    root = root.child(canvas_hud(state, k, viewport));
    col()
        .key("canvas-pane")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_base)
        .radius(k.radius.lg)
        .child(root)
        .child(status_bar(state, k))
}

fn canvas_card(state: &Workspace, id: &NoteId, k: &Kit) -> Option<El> {
    let vault = state.vault.as_ref()?;
    let note = vault.note(id)?;
    let node = *vault.node(id)?;
    let selected = state.canvas.selected.as_ref() == Some(id);
    let editing = state.canvas.editing.as_ref() == Some(id);
    let body_is_empty = note.preview.trim().is_empty();
    let collapse_icon = if node.collapsed {
        &icons::CHEVRON_RIGHT
    } else {
        &icons::CHEVRON_DOWN
    };

    let drag_id = id.clone();
    let key_id = id.as_str().replace('/', "-");
    let drag_area = row()
        .key(format!("card-drag-{key_id}"))
        .grow(1.0)
        .h_full()
        .gap(7.0)
        .center_y()
        .child(icon(&icons::FILE_DOCUMENT, 14.0).color(k.c.icon_muted))
        .child(
            text(note.title.clone())
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate(),
        )
        .on_drag(move |s: &mut Workspace, d, tx| s.on_card_drag(drag_id.clone(), d, tx));

    let pin_id = id.clone();
    let pin = IconButton::new(&crate::icons::PIN)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .pressed(node.pinned)
        .label(if node.pinned {
            "Unpin card"
        } else {
            "Pin card"
        })
        .help(if node.pinned {
            "Unpin card"
        } else {
            "Pin card"
        })
        .on_press_tx(move |s: &mut Workspace, tx| s.toggle_pin(pin_id.clone(), tx))
        .build(k);
    let focus_id = id.clone();
    let focus = IconButton::new(&icons::OUTLINE_SQUARE_ARROW)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .label("Focus note")
        .help("Open in the writer")
        .on_press_tx(move |s: &mut Workspace, tx| s.focus_note_in_writer(focus_id.clone(), tx))
        .build(k);
    let collapse_id = id.clone();
    let collapse = IconButton::new(collapse_icon)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .label(if node.collapsed {
            "Expand card"
        } else {
            "Collapse card"
        })
        .help(if node.collapsed {
            "Expand card"
        } else {
            "Collapse card"
        })
        .on_press_tx(move |s: &mut Workspace, tx| s.toggle_collapse(collapse_id.clone(), tx))
        .build(k);

    let header = row()
        .key(format!("card-header-{key_id}"))
        .w_full()
        .h(42.0)
        .px(9.0)
        .gap(4.0)
        .center_y()
        .fill(k.c.layer_02)
        .border_sides([0.0, 0.0, 1.0, 0.0], k.c.border_muted)
        .child(drag_area)
        .child(pin)
        .child(focus)
        .child(collapse);

    let mut card = col()
        .key(format!("card-{key_id}"))
        .w(node.width)
        .h(node.effective_height())
        .absolute(node.x, node.y)
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .border(
            1.0,
            if selected {
                k.c.text_accent
            } else {
                k.c.border_base
            },
        )
        .clip_rounded(k.radius.lg)
        .child(header);

    if !node.collapsed {
        let body: El = if editing {
            let key = format!("card-editor-{}", id.as_str());
            let input = rune::text_input(&state.canvas.edit, k.ty.body)
                .key(key)
                .label("Card note body")
                .w_full()
                .min_h(0.0)
                .color(k.c.text_base)
                .caret(k.c.text_accent, k.selection())
                .on_edit(|s: &mut Workspace| &mut s.canvas.edit)
                .on_input_change(|s: &mut Workspace, tx| s.on_card_edit_change(tx));
            col()
                .key(format!("card-editor-scroll-{key_id}"))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .padding(10.0)
                .child(input)
        } else if body_is_empty {
            col()
                .w_full()
                .h_full()
                .padding(12.0)
                .child(text("Empty note").font(k.ty.ui).color(k.c.text_muted))
        } else {
            let memo_key = format!("card-markdown-{key_id}");
            let rendered = rune::memo(memo_key, (note.revision, k.dark), move || {
                let body_text =
                    markdown::display_markdown(&markdown::body_without_title(&note.body));
                Markdown::new(body_text)
                    .style(MarkdownStyle::from_kit(k).task_checkbox(
                        14.0,
                        3.0,
                        0.0,
                        None,
                        k.c.bg_accent,
                        k.c.text_inverse,
                        k.c.layer_02,
                        k.c.border_strong,
                    ))
                    .tasks_read_only()
                    .on_link_tx(|s: &mut Workspace, url, tx| s.open_link_url(url, tx))
                    .build(k)
            });
            col()
                .key(format!("card-markdown-{key_id}"))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(12.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_edge_fade(12.0)
                .child(rendered)
        };
        card = card.child(body);
    }

    let select_id = id.clone();
    let edit_id = id.clone();
    card = card
        .on_press_tx(move |s: &mut Workspace, tx| s.select_card(select_id.clone(), tx))
        .on_double_press_tx(move |s: &mut Workspace, tx| s.begin_card_edit(edit_id.clone(), tx));

    if !node.collapsed {
        let resize_id = id.clone();
        let resize = el()
            .key(format!("card-resize-{key_id}"))
            .absolute(node.width - 16.0, node.effective_height() - 16.0)
            .size(16.0, 16.0)
            .cursor(Cursor::ResizeNwse)
            .on_drag(move |s: &mut Workspace, d, tx| s.on_card_resize(resize_id.clone(), d, tx));
        card = card.child(resize);
    }
    Some(card)
}

fn minimap_ui(state: &Workspace, vault: &Vault, k: &Kit, viewport: [f32; 2]) -> El {
    let size = [176.0, 112.0];
    let left = (viewport[0] - size[0] - 16.0).max(8.0);
    let top = (viewport[1] - size[1] - 52.0 - 16.0).max(8.0);
    let shape = canvas::minimap_shape(
        &vault.canvas.nodes,
        state.canvas.camera,
        viewport,
        size,
        state.canvas.selected.as_ref(),
        crate::canvas::MinimapColors {
            card: k.c.text_faint.alpha(0.45),
            active: k.c.text_accent,
            frame: k.c.border_focus,
        },
    );
    rune::canvas(shape)
        .key("canvas-minimap")
        .absolute(left, top)
        .size(size[0], size[1])
        .radius(k.radius.md)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .on_any_press(|s: &mut Workspace, button, p, tx| {
            if button != PointerButton::Primary || p.x < 0.0 || p.y < 0.0 || p.x > p.w || p.y > p.h
            {
                return;
            }
            let nodes = s
                .vault
                .as_ref()
                .map(|v| v.canvas.nodes.clone())
                .unwrap_or_default();
            let viewport = s.canvas.viewport;
            if let Some(world) = canvas::minimap_world_at(
                [p.x, p.y],
                &nodes,
                s.canvas.camera,
                viewport,
                [176.0, 112.0],
            ) {
                let camera = &mut s.canvas.camera;
                camera.pan = [
                    viewport[0] * 0.5 - world[0] * camera.zoom,
                    viewport[1] * 0.5 - world[1] * camera.zoom,
                ];
                tx.instant();
            }
        })
}

fn canvas_hud(state: &Workspace, k: &Kit, viewport: [f32; 2]) -> El {
    let zoom = (state.canvas.camera.zoom * 100.0).round() as i32;
    let bar_width = 366.0;
    let left = (viewport[0] - bar_width - 16.0).max(8.0);
    let top = (viewport[1] - 36.0 - 16.0).max(8.0);
    let minus = IconButton::new(&icons::MINUS)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .label("Zoom out")
        .help(format!("Zoom out — {}", crate::shortcuts::chord("-")))
        .on_press_tx(|s: &mut Workspace, tx| s.zoom_canvas(0.9, tx))
        .build(k);
    let plus = IconButton::new(&icons::PLUS)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .label("Zoom in")
        .help(format!("Zoom in — {}", crate::shortcuts::chord("+")))
        .on_press_tx(|s: &mut Workspace, tx| s.zoom_canvas(1.1, tx))
        .build(k);
    let separator = el().size(1.0, 18.0).fill(k.c.border_muted);
    let fit = Button::new("Fit")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .icon(&icons::EXPAND)
        .shortcut(crate::shortcuts::chord("1"))
        .on_press_tx(|s: &mut Workspace, tx| {
            s.canvas.fit_requested = true;
            tx.request_poll();
        })
        .build(k);
    let new_card = Button::new("New card")
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Small)
        .icon(&icons::GRID_PLUS)
        .on_press_tx(|s: &mut Workspace, tx| s.new_card_at_center(tx))
        .build(k);
    let arrange = Button::new("Arrange")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .icon(&icons::LAYOUT_BOTTOM)
        .on_press_tx(|s: &mut Workspace, tx| s.auto_arrange(tx))
        .build(k);
    let bar = row()
        .key("canvas-hud")
        .absolute(left, top)
        .w(bar_width)
        .h(36.0)
        .px(5.0)
        .gap(3.0)
        .center_y()
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
        .child(minus)
        .child(
            text(format!("{zoom}%"))
                .w(44.0)
                .center()
                .font(k.ty.mono)
                .color(k.c.text_muted),
        )
        .child(plus)
        .child(separator)
        .child(fit)
        .child(new_card)
        .child(arrange);
    k.elevate(bar, &k.elevation.floating)
}

fn path_label(vault: &Vault, note: &Note) -> String {
    let rel = note
        .path
        .strip_prefix(&vault.root)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| note.path.display().to_string());
    let folder = vault
        .root
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "vault".into());
    format!("{folder}/{rel}")
}

fn vault_folder_label(vault: &Vault) -> String {
    vault
        .root
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| vault.root.display().to_string())
}

fn relative_time(time: SystemTime) -> String {
    let now = SystemTime::now();
    let Ok(elapsed) = now.duration_since(time) else {
        return "now".into();
    };
    let secs = elapsed.as_secs();
    if secs < 60 {
        "now".into()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else if secs < 7 * 86_400 {
        format!("{}d", secs / 86_400)
    } else {
        let ms = time
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let local = rune::LocalTime::at(ms);
        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let month = months
            .get(local.month.saturating_sub(1) as usize)
            .copied()
            .unwrap_or("");
        format!("{month} {}", local.day)
    }
}

fn current_date() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let local = rune::LocalTime::at(ms);
    format!("{:04}-{:02}-{:02}", local.year, local.month, local.day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_time_reads_naturally() {
        let now = SystemTime::now();
        assert_eq!(relative_time(now), "now");
        assert_eq!(relative_time(now - Duration::from_secs(120)), "2m");
    }

    #[test]
    fn daily_date_is_iso() {
        let date = current_date();
        assert_eq!(date.len(), 10);
        assert_eq!(&date[4..5], "-");
    }
}
