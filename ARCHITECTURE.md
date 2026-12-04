# Architecture

Rune Notes is a native Rust desktop app built on the [`anomalyco/rune`](https://github.com/anomalyco/rune) UI framework. Rune is not a GPUI component library: it owns its element tree, layout, text and GPU renderer. This app therefore uses Rune's native application model, not GPUI.

## Pinned dependencies

| Crate | Purpose |
|---|---|
| `rune` | `AppSpec`/`App`, `El`, `Cx`, `Tx`, `TextEdit`, `Shape`, `canvas`, native window and input |
| `rune-kit` | `SplitView`, `Sidebar`, `Toolbar`, `SegmentedControl`, `Dialog`, `SidebarRow`, `Markdown`, buttons, scroll bars |
| `rune-theme-opencode` | `kit(dark)` semantic tokens, `THEME`, `FONTS`, `FAMILIES`, icon catalog |
| `notify` | Recursive vault watcher |
| `serde` + `serde_json` | `.canvas.json` and app config |

All Rune packages and the required `winit`, `sctk-adwaita`, `parley_engine`, `wgpu-hal`, `naga`, `accesskit_*` patches are pinned to:

```text
579565039d2920c60641f24608928ddd0286ee68
```

## Modules

| File | Responsibility |
|---|---|
| `src/main.rs` | `rune::App::new(AppSpec { ... })`, theme fonts, global key fallback, close/quit flush |
| `src/workspace.rs` | Root `view`, `SplitView` shell, toolbar, sidebar, editor pane, canvas pane, dialogs, key routing, autosave orchestration |
| `src/editor.rs` | Owns `rune::TextEdit`; maps Markdown analysis to `rune::Span`, `LineFill`, `MarkRange` pills; editor input. The workspace switches between this source buffer and a rendered `Markdown` preview. |
| `src/markdown.rs` | Dependency-free Markdown scanner: headings, quotes, lists, tasks, fences, inline code, emphasis, links, `[[wikilinks]]` |
| `src/canvas.rs` | Camera transforms, pan/zoom, card drag/resize, grid and connection `Shape`s, minimap geometry |
| `src/palette.rs` | Palette items/actions, fuzzy ranking, keyboard selection state |
| `src/storage/` | Vault loading, starter notes, atomic writes, debounce, `.canvas.json`, watcher, incremental index |
| `src/model.rs` | `Note`, `NoteId`, `WikiLink`, `CanvasNode`, `CanvasDocument`, `AppConfig`, `Mode` |
| `src/icons.rs` | Three custom monochrome `rune::Icon`s (pin, sun, moon); everything else comes from the theme catalog |

## Rune primitives used

- Application: `rune::App`, `AppSpec`, `Chrome`, `ColorScheme`, `Waker`, `task::spawn`.
- Layout: `col`, `row`, `el`, `spacer`, `absolute`, `size`, `grow`, `min_h`, `clip_soft`, `offset`, `scale`, `origin`.
- Design system: `rune_kit::Kit`; semantic colors `k.c.page`, `bg_deep`, `bg_base`, `layer_01..03`, `text_base/muted/faint/accent`, `border_muted/base/strong/focus`, `bg_accent`, `success/warning/danger`; type `k.ty.ui`, `ui_medium`, `ui_compact`, `body`, `caption()`, `mono`; `k.radius`, `k.motion`, `k.elevation`, `k.selection()`.
- Components: `SplitView`, `Sidebar`, `SidebarHeader`, `SidebarSection`, `SidebarRow`, `Toolbar`, `SegmentedControl`, `Button`, `IconButton`, `Dialog`, `Markdown`, `PaneState`.
- Text: `rune::TextEdit`, `rune::text_input`, `Span`, `LineFill`, `Mark::Pill`, `PillStyle`, `Cx::caret`.
- Canvas: `rune::Shape`, `Path`, `LineCap`, `canvas`, `Cursor`, `Drag`, `WheelEvent`, `MagnifyEvent`, `on_layout_tx`, `on_pointer_move_local`.
- OS/actions: `Tx::copy`, `Tx::reveal_path`, `Tx::open_url`, `Tx::set_color_scheme`, `Tx::take_raw_pointer_buttons`.

## Storage

- Vault default: `~/Documents/RuneNotes`, overridable with `RUNE_NOTES_VAULT` or `--vault <path>`.
- First launch creates `inbox.md`, `keyboard-shortcuts.md` and a `.rune-notes-initialized` marker.
- Notes are clean Markdown files. Spatial state lives in `.canvas.json`:
  ```json
  {
    "version": 1,
    "nodes": {
      "inbox": { "x": 96, "y": 96, "width": 320, "height": 240, "pinned": true, "collapsed": false }
    }
  }
  ```
- Every write goes through `storage/atomic.rs`: unique temp file in the same directory, `write_all`, `sync_all`, `rename`, directory fsync on Unix.
- Editor saves debounce at 300 ms; canvas sidecar at 150 ms. `on_close`/`on_quit` flush synchronously.
- `notify` watches recursively, wakes the Rune `Waker`, and `poll` reconciles files that are not locally dirty. Self-writes are ignored for 2 seconds.
- `SearchIndex` keeps title/body token postings per note; an edit removes and re-adds only that note's tokens.

## Canvas model

- `Camera { zoom, pan }` with `screen_to_world` / `world_to_screen`.
- Zoom clamp: `0.25..=2.0`; fit never zooms above `1.0`.
- Pan: middle drag, `Space` + left drag, trackpad scroll; zoom: `Cmd/Ctrl` + scroll, pinch, `Cmd +/-`.
- Cards are absolutely positioned inside a `24,000 × 24,000` world layer scaled and offset by the camera; the viewport clips.
- Drag deltas are divided by zoom; `Shift` snaps to a 16-point grid. Resize clamps to card min/max.
- Connections are cubic bézier `Path`s built from resolved `[[wikilinks]]`; both cards must exist.
- The minimap is a `Shape` of node rectangles plus the current viewport; pressing it recenters the camera.

## Key routing

`AppSpec::on_key` handles app shortcuts when no control is focused. The root `El::on_key_preview` catches global chords before the focused editor. The focused `TextEdit` receives `on_input_key` for the `[[` popup and `Esc`. The command palette is a `Dialog` with its own focus trap and input key handling.

Documented bindings live in the generated `keyboard-shortcuts.md` note.

## Performance invariants

- One `markdown::inspect` pass per edit. The resulting `MarkdownInfo` feeds both the editor paint and the vault note/index update.
- `Note::revision` is bumped only when the parsed body changes. Rendered canvas cards and the writer's Preview body are `rune::memo` trees keyed by `(revision, theme)`, so pan, zoom, selection, and unrelated UI state do not re-parse or rebuild Markdown.
- Canvas link resolution builds one title/stem/id lookup per graph rebuild instead of scanning the vault once per wikilink.
- Editor and canvas mutations mark state dirty and schedule one debounced save; they do not request extra frames for data that the current commit already renders.
- `CanvasState::pointer`, `EditorState::set_text`, and `Vault::update_body` were removed as dead paths; callers now use the analysis-aware APIs.

## Process and recovery

- `--version` exits before GPU or window setup, so packagers and scripts can
  identify a build without a display.
- A panic hook appends the panic payload, source location, version and backtrace
  to `<platform log dir>/com.rune.notes/crash.log`. It then calls the default
  hook so terminal builds still print to stderr.
- A malformed `config.json` is renamed to `config.corrupt-<unix-ms>.json` before
  defaults are written, so the user's previous settings remain recoverable.
- `RUNE_DIRS_ROOT` moves config, logs, cache and state under one test root. QA
  commands use it together with a temporary `RUNE_NOTES_VAULT`.
- Released app bundles include `LICENSE`, `THIRD_PARTY_NOTICES.md` and the font
  licenses under `Contents/Resources/`.
