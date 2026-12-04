//! Rune Notes: a local-first Markdown workspace with a spatial canvas.

#![forbid(unsafe_code)]

mod canvas;
mod editor;
mod icons;
mod markdown;
mod model;
mod palette;
mod shortcuts;
mod storage;
mod workspace;

use rune::{App, AppSpec, Chrome, ColorScheme};

const APP_ID: &str = "com.rune.notes";
pub const RUNE_REV: &str = "579565039d2920c60641f24608928ddd0286ee68";

fn print_version_if_requested() -> bool {
    if !std::env::args_os().any(|arg| arg == "--version" || arg == "-V") {
        return false;
    }
    println!(
        "Rune Notes {}\nRune UI {}\nMIT License",
        env!("CARGO_PKG_VERSION"),
        &RUNE_REV[..12]
    );
    true
}

/// Keep a local crash record for GUI launches, where stderr is usually invisible.
fn install_crash_log() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = if let Some(text) = info.payload().downcast_ref::<&str>() {
            (*text).to_owned()
        } else if let Some(text) = info.payload().downcast_ref::<String>() {
            text.clone()
        } else {
            "non-string panic payload".to_owned()
        };
        let location = info
            .location()
            .map(|loc| format!("{}:{}", loc.file(), loc.line()))
            .unwrap_or_else(|| "unknown location".to_owned());
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let record = format!(
            "=== Rune Notes {} ===\nunix={unix}\npanic at {location}: {payload}\n\n{}\n",
            env!("CARGO_PKG_VERSION"),
            std::backtrace::Backtrace::force_capture()
        );
        if let Some(dirs) = rune::dirs::AppDirs::new(APP_ID) {
            let dir = dirs.logs();
            let path = dir.join("crash.log");
            let _ = std::fs::create_dir_all(dir);
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                use std::io::Write;
                let _ = writeln!(file, "{record}");
            }
        }
        default_hook(info);
    }));
}

fn canvas_scene(state: &mut workspace::Workspace) {
    let id = model::NoteId::new("inbox");
    if let Some(note) = state.vault.as_ref().and_then(|v| v.note(&id)) {
        state.active = Some(id.clone());
        state
            .editor
            .load(note, rune_theme_opencode::kit(state.config.dark));
    }
    state.mode = model::Mode::Canvas;
    state.canvas.selected = state.active.clone();
    state.canvas.fit_requested = true;
}

fn inbox_scene(state: &mut workspace::Workspace) {
    let id = model::NoteId::new("inbox");
    if let Some(note) = state.vault.as_ref().and_then(|v| v.note(&id)) {
        state.active = Some(id);
        state
            .editor
            .load(note, rune_theme_opencode::kit(state.config.dark));
        state.mode = model::Mode::Write;
        state.preview = false;
    }
}

fn palette_scene(state: &mut workspace::Workspace) {
    if let Some(vault) = &state.vault {
        let notes = vault
            .sorted_ids()
            .into_iter()
            .filter_map(|id| {
                vault
                    .note(&id)
                    .map(|note| (id.clone(), note.title.clone(), note.id.as_str().to_owned()))
            })
            .collect::<Vec<_>>();
        state.palette.open(&notes);
    }
}

fn about_scene(state: &mut workspace::Workspace) {
    state.about_open = true;
}

fn vault_scene(state: &mut workspace::Workspace) {
    state.vault_dialog_open = true;
    state.vault_edit = rune::TextEdit::new(state.config.vault.display().to_string());
}

fn preview_scene(state: &mut workspace::Workspace) {
    let id = model::NoteId::new("inbox");
    if let Some(note) = state.vault.as_ref().and_then(|v| v.note(&id)) {
        state.active = Some(id);
        state
            .editor
            .load(note, rune_theme_opencode::kit(state.config.dark));
        state.mode = model::Mode::Write;
        state.preview = true;
    }
}

fn dark_scene(state: &mut workspace::Workspace) {
    state.config.dark = true;
    let text = state.editor.edit.text.clone();
    state.editor.refresh(&text, rune_theme_opencode::kit(true));
}

fn light_scene(state: &mut workspace::Workspace) {
    state.config.dark = false;
    let text = state.editor.edit.text.clone();
    state.editor.refresh(&text, rune_theme_opencode::kit(false));
}

fn main() {
    if print_version_if_requested() {
        return;
    }
    install_crash_log();
    rune::prewarm_gpu();
    rune::set_app_id(APP_ID);
    let spec = AppSpec {
        title: "Rune Notes",
        size: (1280.0, 820.0),
        min_size: Some((960.0, 620.0)),
        init: workspace::Workspace::load,
        view: workspace::view,
        scenes: &[
            ("canvas", canvas_scene),
            ("inbox", inbox_scene),
            ("palette", palette_scene),
            ("light", light_scene),
            ("dark", dark_scene),
            ("preview", preview_scene),
            ("about", about_scene),
            ("vault", vault_scene),
        ],
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        setup: Some(workspace::setup),
        poll: Some(workspace::poll),
        on_key: Some(workspace::on_app_key),
    };
    App::new(spec)
        .chrome(Chrome {
            full_size_content: true,
            traffic_lights: Some((16.0, 17.0)),
            drag_regions: true,
        })
        .color_scheme(ColorScheme::Dark)
        .on_close(workspace::flush_on_close)
        .on_quit(workspace::flush_on_close)
        .run();
}
